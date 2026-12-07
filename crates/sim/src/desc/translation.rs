//! What `#[instruction]` gives a translator: each encoding's lowering, a decode function whose [`Instance`] holds the
//! instruction word, its effects and cost, and the function that writes its code (specs/planned/handler-tier/
//! translator.md, specs/planned/vectors-and-speed/compile-buffers.md). The ISA names the three types in its
//! instructions' `fn emit(&self, x: &mut X)`, `fn effects(&self) -> E`, and `fn cost(&self) -> C`; an instance
//! writes its code through `fn(u32, &mut X)`, which decodes the word again into a value on the stack. An instruction
//! may state its facts, `fn facts(&self) -> I::Facts`, which no lowering reads: each encoding gives them for a word
//! (`Encoding::facts`), off the translator's path (specs/planned/hw-oracle/facts.md).

use super::decode::Decoded;
use super::isa::{Instruction, Isa};

/// A decoded instruction as the instruction describes it: the functions an instance of its encoding implements.
pub trait Translation<X, E, C>: Instruction {
    /// Writes the instance's code.
    fn emit(&self, x: &mut X);
    /// What the instance reads and writes besides its registers.
    fn effects(&self) -> E;
    /// The instance's cost class.
    fn cost(&self) -> C;
    /// What the instance does that its fields don't say: by default the ISA's empty facts.
    fn facts(&self) -> <Self::Isa as Isa>::Facts {
        <Self::Isa as Isa>::Facts::default()
    }
}

/// A decoded instance as the translator sees it, without an allocation.
///
/// It holds its word, its effects, its cost class, and `emit`, the encoding's function that writes the code of the
/// word: `fn(u32, &mut X)` for the ISA's emitter `X`.
#[derive(Clone, Copy, Debug)]
pub struct Instance<F, E, C> {
    word: u32,
    effects: E,
    cost: C,
    emit: F,
}

impl<F: Copy, E: Copy, C: Copy> Instance<F, E, C> {
    /// The instance of `word`, with its `effects`, its `cost`, and its encoding's `emit`.
    #[must_use]
    pub const fn new(word: u32, effects: E, cost: C, emit: F) -> Self {
        Self {
            word,
            effects,
            cost,
            emit,
        }
    }

    /// The instruction word.
    #[must_use]
    pub const fn word(&self) -> u32 {
        self.word
    }

    /// What the instance reads and writes besides its registers.
    #[must_use]
    pub const fn effects(&self) -> E {
        self.effects
    }

    /// The instance's cost class.
    #[must_use]
    pub const fn cost(&self) -> C {
        self.cost
    }

    /// The function that writes the code of [`Instance::word`].
    #[must_use]
    pub const fn emit(&self) -> F {
        self.emit
    }
}

/// The lowering of one encoding: the instance of an instruction word that matches the encoding's pattern, `F` the
/// ISA's `fn(u32, &mut X)`.
pub type Lowering<F, E, C> = fn(u32) -> Decoded<Instance<F, E, C>>;

/// An instruction's lowerings, one per encoding of its entry, in the entry's order.
pub trait Lowered<F: 'static, E: 'static, C: 'static>: Instruction {
    /// The lowerings.
    const LOWERINGS: &'static [Lowering<F, E, C>];
}
