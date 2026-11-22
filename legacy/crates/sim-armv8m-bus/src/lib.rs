#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

use sim_periph::BusError;
use sim_periph::access::{MemorySystem, NeutralAttrs};

/// The memory system of an Armv8-M core on AHB5: the attributes and the errors of every access of an Armv8-M chip.
///
/// ```
/// use sim_armv8m_bus::Armv8mAhb5;
/// use sim_periph::BusError;
/// use sim_periph::access::{MemorySystem, NeutralAttrs};
///
/// fn secure_only(attrs: &<Armv8mAhb5 as MemorySystem>::Attrs) -> bool {
///     attrs.secure()
/// }
///
/// assert!(secure_only(&NeutralAttrs::PRIVILEGED));
/// let refused: <Armv8mAhb5 as MemorySystem>::Error = BusError::Denied;
/// assert_eq!(refused, BusError::Denied);
/// ```
#[derive(Debug)]
pub enum Armv8mAhb5 {}

impl MemorySystem for Armv8mAhb5 {
    type Attrs = NeutralAttrs;
    type Error = BusError;
}
