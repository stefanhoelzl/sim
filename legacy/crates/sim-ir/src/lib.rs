#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

mod builder;
#[cfg(feature = "eval")]
pub mod eval;
mod op;
pub mod passes;
mod rules;
pub mod semantics;
#[cfg(feature = "testgen")]
pub mod testgen;
mod types;

pub use builder::Builder;
pub use op::{
    BinOp, Block, BlockStart, CmpOp, DivByZero, DivOverflow, DivSemantics, Op, Terminator,
    Translation, UnOp,
};
pub use passes::{optimize, optimize_reading};
pub use rules::{MAX_INDEX, VerifyError};
pub use sim_types::{AccessKind, RegId, Size};
pub use types::{HelperId, LabelId, TrapId, Ty, Val, WaitKind};
