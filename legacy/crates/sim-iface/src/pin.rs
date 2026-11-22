//! The digital part of the pin types (docs/reference/interfaces/pin.md, "Definition" and "Resolution").
//!
//! [`Drive`] is what one party contributes to a pin net, [`DigitalLevel`] what the net resolves to and
//! [`Resolved`] what it delivers to every party. The three live in the peripheral API (`sim_periph`), because a
//! pin pair's input half keeps its wire's [`Resolved`]; this module re-exports them, so their paths stay those of the
//! pin interface.

pub use sim_periph::{DigitalLevel, Drive, Resolved};

#[cfg(test)]
#[path = "pin_tests.rs"]
mod tests;
