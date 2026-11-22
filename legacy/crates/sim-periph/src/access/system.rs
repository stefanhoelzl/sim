//! The memory system: the types every access carries.

use std::hash::Hash;

use super::{BusError, NeutralAttrs};

/// A core architecture together with its bus protocol: it fixes the types every access carries.
///
/// ```
/// use sim_periph::access::{BusError, MemorySystem, NeutralAttrs};
///
/// #[derive(Debug)]
/// enum Bus {}
///
/// impl MemorySystem for Bus {
///     type Attrs = NeutralAttrs;
///     type Error = BusError;
/// }
/// ```
pub trait MemorySystem {
    /// The attributes an access carries.
    type Attrs: Clone + PartialEq + Hash;
    /// Every error an access can answer.
    type Error: Clone + PartialEq;
}

/// The memory system of an access no architecture names: the neutral attributes and the bus error, the two types
/// every memory system names until each architecture brings its own.
#[doc(hidden)]
#[derive(Debug)]
pub enum Neutral {}

impl MemorySystem for Neutral {
    type Attrs = NeutralAttrs;
    type Error = BusError;
}
