//! Instruction descriptions: what an ISA author writes against (specs/architecture/translator.md, "Descriptions and
//! decoding").
//!
//! An architecture describes each instruction of its ISA once: a struct of its decoded arguments with an
//! `#[instruction(isa = I)]` impl of its `#[encoding(pattern)]` decode functions in plain Rust and its translation,
//! `emit`, `effects`, and `cost`, with `facts` where it states what a word does that its fields don't say
//! ([`Isa::Facts`]; by default the empty facts).
//! A pattern's field `name: Type[width]` has a type the ISA defines, a [`Field`] of the ISA whose kind is one of
//! [`Isa::FieldKind`]; a later `name[width]` joins more bits to it, in pattern order, and the decode function takes
//! one value of `Type`. The decode tables are computed at compile time from the ISA's [`Isa::INSTRUCTIONS`]; a lookup
//! gives an encoding, whose lowering decodes the word to the instance the translator writes.
//!
//! ```text
//!  #[instruction] ──► Instruction::ENTRY ──► Isa::INSTRUCTIONS ──► decode tables (const) ──► instruction, encoding
//!       └──────────► Lowered::LOWERINGS ──────────────────────────────────────────────────► instance ──► emit
//! ```
//!
//! A one-instruction ISA, whose translation writes into a `Vec<u32>`; its immediate joins two parts, and its facts
//! say whether a word adds nothing:
//!
//! ```
//! use sim::desc::{Decode, Decoded, Field, Instruction, InstructionEntry, Isa, RegNotPc, encoding, instruction};
//! use sim::memory::Width;
//!
//! #[derive(Clone, Copy, Debug)]
//! pub struct Tiny;
//!
//! /// What a field of `Tiny` holds.
//! #[derive(Clone, Copy, Debug, PartialEq, Eq)]
//! pub enum Kind {
//!     /// A register the instruction writes.
//!     Destination,
//!     /// An immediate.
//!     Immediate,
//! }
//!
//! impl Isa for Tiny {
//!     type FieldKind = Kind;
//!     /// Whether a word adds nothing.
//!     type Facts = bool;
//!     const INSTRUCTIONS: &'static [&'static InstructionEntry<Self>] = &[&<AddImm as Instruction>::ENTRY];
//!
//!     fn length(first_halfword: u16) -> Width {
//!         let _ = first_halfword;
//!         Width::W16
//!     }
//! }
//!
//! /// A register an instruction writes, 4 bits.
//! #[derive(Clone, Copy, Debug)]
//! pub struct Dst(u32);
//!
//! impl Field<Tiny, 4> for Dst {
//!     const KIND: Kind = Kind::Destination;
//!
//!     fn from_bits(bits: u32) -> Self {
//!         Self(bits)
//!     }
//! }
//!
//! /// An immediate of `N` bits.
//! #[derive(Clone, Copy, Debug)]
//! pub struct Imm<const N: u32>(u32);
//!
//! impl<const N: u32> Field<Tiny, N> for Imm<N> {
//!     const KIND: Kind = Kind::Immediate;
//!
//!     fn from_bits(bits: u32) -> Self {
//!         Self(bits)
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
//!     fn facts(&self) -> bool {
//!         self.imm == 0
//!     }
//!
//!     #[encoding(0b0001, imm: Imm<8>[4], d: Dst[4], imm[4])]
//!     fn t1(imm: Imm<8>, d: Dst) -> Decoded<Self> {
//!         Ok(Self { d: RegNotPc::new(d.0).ok_or(Decode::Unpredictable)?, imm: imm.0 })
//!     }
//! }
//!
//! let t1 = &<AddImm as Instruction>::ENTRY.encodings()[0];
//! assert_eq!(<AddImm as Instruction>::ENTRY.name(), "ADDI");
//! assert_eq!(t1.decode(0x10F1).map(|r| r.length()), Err(Decode::Unpredictable));
//! assert_eq!(t1.decode(0x1205).map(|r| r.length()), Ok(2));
//! assert_eq!((t1.facts(0x1205), t1.facts(0x1000)), (Ok(false), Ok(true)));
//! assert_eq!(t1.facts(0x10F0), Err(Decode::Unpredictable));
//! let imm = &t1.fields()[0];
//! assert_eq!((imm.name(), imm.parts(), imm.kind()), ("imm", &[(8, 4), (0, 4)][..], Kind::Immediate));
//! ```

mod decode;
mod field;
mod isa;
mod tables;
mod translation;
mod value;

pub use decode::{Decode, Decoded, InstructionEntry};
pub use field::Field;
pub use isa::{Instruction, Isa};
pub use sim_macros::{encoding, instruction, x86};
pub use value::{Reg, RegNotPc};

/// What only the output of the macros, the translator, and the vector generator (sim-vectors, which reads the encodings
/// and their fields) use: the encodings, the records, the decode tables with their sizes, and the translation traits.
/// Not for an ISA author.
#[doc(hidden)]
pub mod __private {
    pub use super::decode::{Encoding, Pattern, Record};
    pub use super::field::EncodingField;
    pub use super::tables::{
        Group, HALFWORDS, MAX_ENCODINGS, MAX_GROUPS, Plan, SPAN, Tables, Wide, table16,
    };
    pub use super::translation::{Instance, Lowered, Lowering, Translation};
}
