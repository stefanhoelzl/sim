//! Instruction descriptions: what an ISA author writes against (specs/planned/handler-tier/descriptions.md).
//!
//! An ISA declares its state with `#[derive(CoreState)]` and describes each instruction once: a struct of its
//! arguments with an `#[instruction(isa = I)]` impl of one `#[ir] fn operation(&self, isa: &I)` and its
//! `#[encoding(pattern)]` decode functions in plain Rust. `#[ir]` translates Rust syntax into a `const` IR: a
//! root's (an operation, the ISA's `step` and `reset`) an [`Ir`] constant, a helper's a `const fn` that adds its ops
//! to its caller's builder. The decode tables are computed at compile time from the ISA's [`Isa::INSTRUCTIONS`].
//!
//! ```text
//!  #[instruction] ──► Instruction::ENTRY ──► Isa::INSTRUCTIONS ──► decode tables (const)
//!      │                    │                                         │ decode
//!      ▼                    ▼                                         ▼
//!  #[ir] operation ──► Ir (nodes) ─────────────────────────────► record ──► Isa::STEP
//! ```
//!
//! A one-instruction ISA: sixteen registers, R15 the pc, and an instruction that adds an immediate to a register.
//!
//! ```
//! use sim::desc::{
//!     CoreState, Decode, Decoded, Instruction, InstructionEntry, Ir, IrType, Isa, Reg, RegNotPc, Slot, Word,
//!     encoding, instruction, ir,
//! };
//! use sim::memory::Width;
//!
//! #[derive(CoreState)]
//! pub struct State {
//!     r: [Word; 16],
//! }
//!
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! #[repr(u32)]
//! pub enum Kind {
//!     Undefined,
//! }
//!
//! impl IrType for Kind {
//!     const BITS: u32 = 1;
//!     fn to_word(self) -> u32 {
//!         self as u32
//!     }
//! }
//!
//! #[derive(Clone, Copy, Debug)]
//! pub struct Tiny;
//!
//! impl Isa for Tiny {
//!     type State = State;
//!     type Exception = Kind;
//!     const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[&<AddImm as Instruction>::ENTRY];
//!     const PC: Slot<Word> = State::R.slot(Reg::new(15));
//!     const UNDEFINED: Kind = Kind::Undefined;
//!
//!     /// The pc moved to the next instruction, then the operation.
//!     #[ir]
//!     fn step(&self, operation: Ir<Tiny, (), ()>, length: Word) {
//!         self.state.r[15] = self.state.r[15] + length;
//!         operation();
//!     }
//!
//!     #[ir]
//!     fn reset(&self) {
//!         self.state.r[15] = 0;
//!     }
//!
//!     fn length(first_halfword: u16) -> Width {
//!         let _ = first_halfword;
//!         Width::W16
//!     }
//! }
//!
//! /// Adds an immediate to a register.
//! #[derive(Clone, Copy, Debug)]
//! pub struct AddImm {
//!     d: RegNotPc,
//!     imm: Word,
//! }
//!
//! /// ADDI
//! #[instruction(isa = Tiny)]
//! impl AddImm {
//!     #[ir]
//!     fn operation(&self, isa: &Tiny) {
//!         isa.state.r[self.d] = isa.state.r[self.d] + self.imm;
//!     }
//!
//!     #[encoding(0b0001, d[4], imm[8])]
//!     fn t1(d: u32, imm: u32) -> Decoded<Self> {
//!         Ok(Self { d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?, imm: Word::new(imm) })
//!     }
//! }
//!
//! let entry = &<AddImm as Instruction>::ENTRY;
//! assert_eq!(entry.name(), "ADDI");
//! assert_eq!(entry.encodings()[0].decode(0x1F01).map(|r| r.length()), Err(Decode::Unpredictable));
//! assert_eq!(entry.encodings()[0].decode(0x1205).map(|r| r.args()[..2].to_vec()), Ok(vec![2, 5]));
//! assert!(!Tiny::STEP.nodes().is_empty());
//! ```

mod decode;
mod ir;
mod isa;
mod ops;
mod state;
mod tables;
mod translation;
mod value;

pub use decode::{Decode, Decoded, InstructionEntry};
pub use ir::Ir;
pub use isa::{Instruction, Isa};
pub use sim_macros::{CoreState, encoding, instruction, ir, x86};
pub use state::{CoreState, RegisterFile, RegisterIndex, Slot};
pub use value::{Arithmetic, Bits, Bool, IrType, Logic, Reg, RegNotPc, Word};

/// What only the output of the macros and the executors use: the builder, its handles and ops, the nodes, and the
/// decode tables with their sizes. Not for an ISA author.
#[doc(hidden)]
pub mod __private {
    pub use super::decode::{Encoding, MAX_ARGS, Pattern, Record};
    pub use super::ir::{BinOp, Builder, CAPACITY, DEPTH, Node, Op, V, Var};
    /// The builder's ops, one per IR construct.
    pub mod ops {
        pub use super::super::ops::*;
    }
    pub use super::tables::{
        Group, HALFWORDS, MAX_ENCODINGS, MAX_GROUPS, Plan, SPAN, Tables, Wide, table16,
    };
    pub use super::translation::{Lowered, Lowering, Translation};
}
