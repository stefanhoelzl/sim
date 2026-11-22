#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod costs;
mod decode;
pub mod flags;
pub mod fp;
mod ids;
mod instr;
mod isa;
mod it;
mod translate;

pub use costs::{CostClass, CostTable};
pub use ids::{FpCheckKind, Gpr, Helper, SReg, StateReg, Trap, UsageFault, Wait, Width};
pub use isa::{Config, Thumb};
pub use it::ItState;
