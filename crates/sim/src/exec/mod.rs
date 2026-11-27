//! The ISA and executor traits and the core they meet in; the translator's side of an ISA, [`Translate`], and the
//! block it writes, [`BlockOut`].

mod block;

#[doc(hidden)]
pub use block::__private;
pub use block::{
    Assembler, BlockKey, BlockOut, ExitReason, FaultExit, Finished, HostReg, InvalidExitReason,
    Layout, MapReg, Raise, RegionLayout, SLOW_FAULT, Translate,
};

use core::fmt::Debug;
use core::hash::Hash;

use crate::budget::CycleBudget;
use crate::ir::Unit;
use crate::memory::{AddressSpace, Code, Fault};
use crate::state::{CoreState, Slot};

/// An instruction set: its state words, its translation key, and its translation into IR units. The ISA value
/// carries the cost of its classes, set by the core that builds it.
pub trait Isa {
    /// The names of the state words.
    type Slot: Slot;
    /// The pc and whatever else changes decoding.
    type TranslationKey: Copy + Eq + Hash;
    /// The cost class of an instruction: the core model's table gives each its cycles when it builds the ISA.
    type CostClass: Copy + Debug + Eq + Hash;

    /// The key of the unit that starts at the state's pc.
    fn translation_key(state: &CoreState<Self::Slot>) -> Self::TranslationKey;

    /// The unit of `key`, its instructions fetched from `code`.
    ///
    /// The key holds for the whole unit: an executor runs every instruction of it under `key`. So an instruction
    /// that changes what the key holds, other than the pc, leaves the unit: by `Goto`, by `Sync`, or by a
    /// fall-through out of the unit, never to an instruction of the unit. And an instruction decodes the same in
    /// every unit that holds it, as in the unit that starts at its address under the same key.
    ///
    /// # Errors
    /// The [`Fault`] of the fetch of the unit's first instruction.
    fn translate(
        &self,
        code: &impl Code,
        key: Self::TranslationKey,
    ) -> Result<Unit<Self::Slot>, Fault>;
}

/// A core: its ISA, state, address space, and cycle budget.
#[derive(Clone, Debug)]
pub struct Core<I: Isa> {
    /// The instruction set and the cost of its classes.
    pub isa: I,
    /// The pc and the state words.
    pub state: CoreState<I::Slot>,
    /// The memory.
    pub address_space: AddressSpace,
    /// The core's now and the deadline of its run.
    pub budget: CycleBudget,
}

/// Why a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RunEnd {
    /// The budget reached the deadline at an instruction boundary; the pc is the next instruction.
    BudgetSpent,
    /// An instruction left the unit to the core; the pc is the next instruction.
    Sync,
    /// A breakpoint instruction at `pc` ended the run: the core model resolves it. The pc is `pc`; the
    /// instruction's cost is charged.
    Breakpoint {
        /// The address of the breakpoint instruction.
        pc: u32,
    },
    /// An instruction, or the translation at `pc`, faulted. The pc is `pc`; the instruction's cost isn't
    /// charged, and its slot writes before the fault stay.
    Fault {
        /// The address of the faulting instruction.
        pc: u32,
        /// The fault.
        fault: Fault,
    },
}

/// Runs a core's guest code until its budget is spent, a sync, or a fault. An executor owns its translations.
pub trait Executor<I: Isa> {
    /// Runs `core` from its pc.
    fn run(&mut self, core: &mut Core<I>) -> RunEnd;
}
