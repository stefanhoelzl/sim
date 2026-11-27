//! The traits of a described ISA: [`Isa`] by hand, [`Instruction`] through `#[instruction]`.

use super::decode::InstructionEntry;
use crate::memory::Width;

/// A described instruction set: its instructions and the length of an instruction.
pub trait Isa: Sized + 'static {
    /// Every instruction, as `#[instruction]` gives its entry.
    const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>];

    /// Whether the instruction whose first halfword is `first_halfword` is 16 or 32 bits long.
    fn length(first_halfword: u16) -> Width;
}

/// An instruction: a struct of its arguments, implemented by `#[instruction(isa = I)]` on its `impl`.
pub trait Instruction: Sized + 'static {
    /// The instruction set.
    type Isa: Isa;

    /// The entry of [`Isa::INSTRUCTIONS`]: the name and the encodings.
    const ENTRY: InstructionEntry<Self::Isa>;
}
