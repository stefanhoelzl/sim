//! What `#[instruction]` gives a translator: each encoding's lowering, a decode function whose instance is behind the
//! ISA's emitter, effects, and cost (specs/planned/handler-tier/translator.md). The ISA names the three types in its
//! instructions' `fn emit(&self, x: &mut X)`, `fn effects(&self) -> E`, and `fn cost(&self) -> C`.

use super::decode::Decoded;
use super::isa::Instruction;

/// A decoded instance as the translator sees it.
pub trait Translation<X, E, C> {
    /// Writes the instance's code.
    fn emit(&self, x: &mut X);
    /// What the instance reads and writes besides its registers.
    fn effects(&self) -> E;
    /// The instance's cost class.
    fn cost(&self) -> C;
}

/// The lowering of one encoding: the instance of an instruction word that matches the encoding's pattern.
pub type Lowering<X, E, C> = fn(u32) -> Decoded<Box<dyn Translation<X, E, C>>>;

/// An instruction's lowerings, one per encoding of its entry, in the entry's order.
pub trait Lowered<X: 'static, E: 'static, C: 'static>: Instruction {
    /// The lowerings.
    const LOWERINGS: &'static [Lowering<X, E, C>];
}
