//! Register-file runtime of the register DSL (specs/architecture/register-dsl.md).
//!
//! Generated register modules (crate `sim-svd`, committed under `sim-periph-stm32/src/regs/`) provide a
//! [`RegisterBlock`]: one storage word per register not served by read methods, plus static [`RegDesc`] descriptors.
//! This module holds the bus semantics shared by all blocks: field modes per bit, byte lanes, reserved bits, read
//! actions vs. peek, write-once locks, the access check and the unmapped/size policies, plus the register access
//! model ([`ReadClass`]). `#[model]` (crate `sim-regs-macro`) generates a model's register table
//! ([`crate::__private::MappedMemory`], `methods`). The block, its image items, and the register table are what
//! generated code names: they are at `sim_periph::__private`.

pub(crate) mod block;
mod desc;
pub(crate) mod fields;
pub(crate) mod image;
pub(crate) mod mapped;
pub(crate) mod methods;
mod read;
pub(crate) mod storage;

pub use block::{Access, RegMut, Unmapped, locate, locate_word};
pub(crate) use block::{Pending, RegisterBlock};
pub use desc::{FieldModes, RegArray, RegDesc, RegId};
pub use fields::{FieldRead, FieldWrite, RegValue};
pub(crate) use fields::{WordCell, WordFields};
pub(crate) use image::ImageVisitor;
pub use methods::AccessDir;
pub use read::{ReadClass, ReadValue};
/// The storage every register block expands to: hidden, as only the generated block names it.
#[doc(hidden)]
pub use storage::RegStorage;

/// The hand-written test block, for the tests of the register-policy layer.
#[cfg(test)]
pub(crate) use block::testing;
