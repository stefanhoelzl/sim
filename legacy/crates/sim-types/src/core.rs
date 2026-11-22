//! The generic core ↔ machine boundary (specs/architecture/core-machine.md): the machine and the JIT are
//! generic over a [`CoreModel`]; the core model reaches guest memory through the machine's [`CoreBus`].

use serde::{Deserialize, Serialize};

use crate::{AccessKind, Addr, Attrs, LayoutOf, Size};

/// What a faulting bus access was for (architecture-neutral; the core model derives its fault status from it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusFaultKind {
    /// A data load or store of an instruction.
    Data,
    /// An instruction fetch.
    Fetch,
    /// Exception stacking or unstacking.
    Stack,
    /// A vector table fetch.
    VectorFetch,
}

impl From<AccessKind> for BusFaultKind {
    fn from(kind: AccessKind) -> Self {
        match kind {
            AccessKind::Data => Self::Data,
            AccessKind::Fetch => Self::Fetch,
            AccessKind::Stack => Self::Stack,
            AccessKind::VectorFetch => Self::VectorFetch,
        }
    }
}

/// A bus access the machine could not complete (nothing responds, or the target refused the access).
///
/// It comes from the [`CoreBus`] or, for accesses of generated code, as [`CoreEvent::BusFault`]. The core model turns
/// it into the architecture's fault (for example, an Arm `BusFault`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusFault {
    /// The address of the access.
    pub addr: Addr,
    /// What the access was for.
    pub kind: BusFaultKind,
}

/// One access the core model makes itself (stacking, unstacking, vector fetches).
///
/// It says where, how wide and with
/// which bus attributes. The core decides `attrs.privilege` (e.g. the stacked context's privilege for
/// stacking) and `attrs.kind` (what the access is for, also for the fault); the machine makes the access as the
/// core's master (it sets `attrs.master` and `attrs.debug`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoreAccess {
    /// The address.
    pub addr: Addr,
    /// The access size.
    pub size: Size,
    /// The bus attributes, with the kind of the access.
    pub attrs: Attrs,
}

/// The machine's bus as seen by a core model: stacking, unstacking and vector fetches.
pub trait CoreBus {
    /// Reads `access.size` bytes at `access.addr`.
    ///
    /// # Errors
    /// [`BusFault`] if the access fails.
    fn read(&mut self, access: CoreAccess) -> Result<u32, BusFault>;

    /// Writes the low `access.size` bytes of `v` at `access.addr`.
    ///
    /// # Errors
    /// [`BusFault`] if the access fails.
    fn write(&mut self, access: CoreAccess, v: u32) -> Result<(), BusFault>;
}

/// What a wait instruction waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WaitFor {
    /// An interrupt (Arm WFI, RISC-V WFI).
    Interrupt,
    /// An event or an interrupt (Arm WFE).
    Event,
}

/// What the machine reports to the core's `on_event` (`sim_periph::Cpu::on_event`, core-machine.md "The core
/// boundary").
///
/// After every stop of generated
/// code its event (`Ran` where no instruction event stopped it), and before a run or a step `Pending` if a
/// handler other than this call ran on the core since its last call. The core decides itself what is due.
///
/// Before the call the machine leaves the core's program counter at the instruction execution continues
/// with: the next instruction for `Ran` and `Wait` (and for `Pending`: no instruction ran); the breakpointed
/// instruction (not executed) for `Breakpoint`; per trap as documented by the core's `Trap` type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoreEvent<T> {
    /// No instruction ran since the last call, but a handler ran on the core (an interrupt or other input,
    /// a timer of the core, a debugger access, the start or a reset release): the core checks its own state.
    Pending,
    /// Instructions ran and stopped without an instruction event (a used-up budget, a single step, an exit
    /// the machine requested, e.g. after a non-pure handler or helper of the core).
    Ran,
    /// A synchronous event raised by an instruction.
    Trap(T),
    /// A bus fault of an instruction's data access or of an instruction fetch (precise; the program counter is
    /// at the faulting instruction).
    BusFault(BusFault),
    /// An indirect branch to a target the core handles itself (e.g. Arm `EXC_RETURN` values). The run did not
    /// count the branch as retired (`stop_cycles`: its cycles); the core adds them if it treats the branch as
    /// a plain one that completed.
    IndirectBranch {
        /// The branch target.
        target: u32,
        /// The cycles of the branch instruction, not counted in the run's retired cycles.
        stop_cycles: u64,
    },
    /// A wait instruction.
    Wait(WaitFor),
    /// Execution reached an address of the core's breakpoints (`addr`): the core handles the debug event.
    Breakpoint(u32),
}

/// What the core does now, as the machine sees it ([`CoreModel::run_mode`], re-queried after every event and
/// every delivery to the core).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunMode {
    /// Held in reset or unpowered: nothing executes, time advances.
    Off,
    /// Executing.
    Running,
    /// Executing one instruction at a time, with the core's `on_event` after each (debug stepping).
    Stepping,
    /// Sleeping until a wakeup: nothing executes until the next event or input to the core, then
    /// the core's `on_event` with [`CoreEvent::Pending`].
    Sleeping(WaitFor),
    /// Halted in debug state: nothing executes and no time advances until a debugger resumes the core.
    Halted,
    /// Locked up: nothing executes, time advances (like sleeping) until the core leaves lockup.
    LockedUp,
}

/// A CPU core model behind the generic machine and JIT.
///
/// The guest registers ([`CoreModel::Registers`]) are not part of the core model: they sit next to it (in the
/// machine's core slot), and only the calls that may change them get them (core-machine.md "Registers in place"):
/// the core's `on_event` (exception entry and return, the reset sequence, between runs), the
/// core's helper calls of generated code, and a debugger's register transfer while the core is halted. The
/// core's register hooks and its own timer and input handlers have no path to them. Those calls are the
/// methods of `sim_periph::Cpu`, beside the model's effects.
pub trait CoreModel: Send + 'static {
    /// The register block generated code reads and writes in place (integer fields only); `Default` is its
    /// power-on value, serde its snapshot.
    type Registers: bytemuck::Pod + Default + Send + Serialize + serde::de::DeserializeOwned;
    /// Synchronous events reported by generated code (Arm SVC/UDF/BKPT/faults, RISC-V ECALL/EBREAK, ...).
    type Trap: Copy;
    /// Register → offset map of [`CoreModel::Registers`], which holds it.
    const LAYOUT: &'static LayoutOf<Self::Registers>;

    /// What the core does now.
    fn run_mode(&self) -> RunMode;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_kinds_name_their_fault_kind() {
        let kinds = [
            AccessKind::Data,
            AccessKind::Fetch,
            AccessKind::Stack,
            AccessKind::VectorFetch,
        ];
        assert_eq!(
            kinds.map(BusFaultKind::from),
            [
                BusFaultKind::Data,
                BusFaultKind::Fetch,
                BusFaultKind::Stack,
                BusFaultKind::VectorFetch
            ]
        );
    }
}
