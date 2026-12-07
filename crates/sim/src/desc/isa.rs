//! The traits of a described ISA: [`Isa`] by hand, [`Instruction`] through `#[instruction]`.

use super::decode::InstructionEntry;
use crate::memory::Width;

/// A described instruction set: its instructions, the kinds of its fields, and the length of an instruction.
pub trait Isa: Sized + 'static {
    /// What a field of an encoding holds, as the ISA names it: the [`Field::KIND`](super::Field::KIND) of each of
    /// its field types.
    type FieldKind: Copy + core::fmt::Debug + 'static;

    /// What a word does that its fields don't say, as the ISA states it: the type of each instruction's
    /// [`facts`](super::__private::Translation::facts), whose `Default` is the empty facts of an instruction that
    /// states none.
    type Facts: Copy + core::fmt::Debug + Default + 'static;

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
