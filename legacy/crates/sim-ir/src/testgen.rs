//! Helpers of the tests of this crate and the JIT: deterministic pseudo-random mixing and forged values.
//!
//! The random
//! block generator is in `tests/props/testgen.rs` (property tests, not counted for coverage).

use crate::{Ty, Val};

/// Deterministic pseudo-random mixing (splitmix64 finalizer).
#[must_use]
pub const fn mix(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// A value with a forged index, which the builder never allocates: the test generator's way to produce the invalid
/// operands that the verifier must reject.
#[must_use]
pub const fn forged_val(index: u32, ty: Ty) -> Val {
    Val::new(index, ty)
}
