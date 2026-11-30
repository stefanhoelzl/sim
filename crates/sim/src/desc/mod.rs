//! Instruction descriptions: what an ISA author writes against (specs/planned/handler-tier/descriptions.md,
//! translator.md).
//!
//! An ISA describes each instruction once: a struct of its decoded arguments with an `#[instruction(isa = I)]` impl
//! of its `#[encoding(pattern)]` decode functions in plain Rust and its translation, `emit`, `effects`, and `cost`.
//! The decode tables are computed at compile time from the ISA's [`Isa::INSTRUCTIONS`]; a lookup gives an encoding,
//! whose lowering decodes the word to the instance the translator writes.
//!
//! ```text
//!  #[instruction] ──► Instruction::ENTRY ──► Isa::INSTRUCTIONS ──► decode tables (const) ──► instruction, encoding
//!       └──────────► Lowered::LOWERINGS ──────────────────────────────────────────────────► instance ──► emit
//! ```
//!
//! A one-instruction ISA, whose translation writes into a `Vec<u32>`:
//!
//! ```
//! use sim::desc::{Decode, Decoded, Instruction, InstructionEntry, Isa, RegNotPc, encoding, instruction};
//! use sim::memory::Width;
//!
//! #[derive(Clone, Copy, Debug)]
//! pub struct Tiny;
//!
//! impl Isa for Tiny {
//!     const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[&<AddImm as Instruction>::ENTRY];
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
//!     imm: u32,
//! }
//!
//! /// ADDI
//! #[instruction(isa = Tiny)]
//! impl AddImm {
//!     fn emit(&self, x: &mut Vec<u32>) {
//!         x.extend([self.d.number(), self.imm]);
//!     }
//!
//!     fn effects(&self) -> bool {
//!         false
//!     }
//!
//!     fn cost(&self) -> u32 {
//!         1
//!     }
//!
//!     #[encoding(0b0001, d[4], imm[8])]
//!     fn t1(d: u32, imm: u32) -> Decoded<Self> {
//!         Ok(Self { d: RegNotPc::new(d).ok_or(Decode::Unpredictable)?, imm })
//!     }
//! }
//!
//! let entry = &<AddImm as Instruction>::ENTRY;
//! assert_eq!(entry.name(), "ADDI");
//! assert_eq!(entry.encodings()[0].decode(0x1F01).map(|r| r.length()), Err(Decode::Unpredictable));
//! assert_eq!(entry.encodings()[0].decode(0x1205).map(|r| r.length()), Ok(2));
//! ```

mod decode;
mod isa;
mod tables;
mod translation;
mod value;

pub use decode::{Decode, Decoded, InstructionEntry};
pub use isa::{Instruction, Isa};
pub use sim_macros::{encoding, instruction, x86};
pub use value::{Reg, RegNotPc};

/// What only the output of the macros and the translator use: the encodings, the records, the decode tables with
/// their sizes, and the translation traits. Not for an ISA author.
#[doc(hidden)]
pub mod __private {
    pub use super::decode::{Encoding, Pattern, Record};
    pub use super::tables::{
        Group, HALFWORDS, MAX_ENCODINGS, MAX_GROUPS, Plan, SPAN, Tables, Wide, table16,
    };
    pub use super::translation::{Instance, Lowered, Lowering, Translation};
}
