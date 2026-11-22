#![doc = include_str!("../README.md")]

mod inner;

#[doc = include_str!("guide.md")]
pub mod guide {}

/// The registers, re-exported from a private module.
pub mod regs {
    pub use crate::inner::S;
}

/// A thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Thing;

/// The sum of `a` and `b`.
#[must_use]
pub fn add(a: u32, b: u32) -> u32 {
    a + b
}
