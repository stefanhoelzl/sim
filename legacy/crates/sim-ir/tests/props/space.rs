//! The block space of the property tests.

use crate::state::{FAULT_BASE, FAULTING_HELPER, REG_TYPES};
use crate::testgen::Space;

/// Generated blocks: registers [`REG_TYPES`], memory at `0x2000_0000` and faulting memory at [`FAULT_BASE`].
pub(crate) const SPACE: Space = Space {
    entry: 0x100,
    reg_types: &REG_TYPES,
    max_cycles: 8,
    addresses: &[
        (0x2000_0000, 0xF),
        (0x2000_0000, 0xF),
        (0x2000_0000, 0xF),
        (FAULT_BASE, 0xF),
    ],
    special_helpers: &[FAULTING_HELPER],
    max_instrs: 7,
    max_ops: 9,
};
