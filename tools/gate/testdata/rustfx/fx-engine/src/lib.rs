//! RUSTFX engine crate: out of scope of the mutation run; the item commit changes it (rule G122).

/// Twice `x`.
pub fn double(x: u32) -> u32 {
    x * 2
}
