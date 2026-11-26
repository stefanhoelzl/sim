//! The traits an ISA author implements: [`Isa`] by hand, [`Instruction`] through `#[instruction]`.

use super::decode::InstructionEntry;
use super::ir::Ir;
use super::state::{CoreState, Slot};
use super::value::{IrType, Word};
use crate::memory::Width;

/// A described instruction set: its state, its instructions, the slot of its pc, the length of an instruction, the
/// kinds of exception its IR raises, and its `step` and `reset`.
///
/// `step` and `reset` are `#[ir]` methods of the implementation; `#[ir]` makes them the constants [`Isa::STEP`]
/// and [`Isa::RESET`].
pub trait Isa: Sized + 'static {
    /// The state declaration.
    type State: CoreState;
    /// The kinds of exception `raise` takes.
    type Exception: IrType;

    /// Every instruction, as `#[instruction]` gives its entry.
    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>];

    /// The slot an executor reads after each instruction to find the next one.
    const PC: Slot<Word>;

    /// The kind an UNDEFINED instance raises.
    const UNDEFINED: Self::Exception;

    /// One instruction: what the ISA checks first, the condition test, the operation (the IR argument), and the end
    /// of the instruction, from the instruction's length in bytes (the value input).
    const STEP: Ir<Self, (Ir<Self, (), ()>, Word), ()>;

    /// The reset.
    const RESET: Ir<Self, (), ()>;

    /// Whether the instruction whose first halfword is `first_halfword` is 16 or 32 bits long.
    fn length(first_halfword: u16) -> Width;
}

/// An instruction: a struct of its arguments, implemented by `#[instruction(isa = I)]` on its `impl`.
pub trait Instruction: Sized + 'static {
    /// The instruction set.
    type Isa: Isa;

    /// The operation.
    const OPERATION: Ir<Self::Isa, Self, ()>;

    /// The entry of [`Isa::INSTRUCTIONS`]: the name, the operation, and the encodings.
    const ENTRY: InstructionEntry<Self::Isa>;
}
