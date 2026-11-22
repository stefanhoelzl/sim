//! Guest addresses, address windows and interrupt numbers.

/// A guest physical address (32-bit address space).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct Addr(u32);

impl Addr {
    /// Creates an address.
    #[must_use]
    pub const fn new(a: u32) -> Self {
        Self(a)
    }

    /// The raw address.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }

    /// `self + offset` with 32-bit wrap-around, as guest address arithmetic does.
    #[must_use]
    pub const fn wrapping_add(self, offset: u32) -> Self {
        Self(self.0.wrapping_add(offset))
    }

    /// `self + offset`, or `None` if it leaves the 32-bit address space (for region arithmetic).
    #[must_use]
    pub const fn checked_add(self, offset: u32) -> Option<Self> {
        match self.0.checked_add(offset) {
            Some(a) => Some(Self(a)),
            None => None,
        }
    }

    /// The offset of `self` from `base`, or `None` if `self` is below `base`.
    #[must_use]
    pub const fn offset_from(self, base: Self) -> Option<u32> {
        self.0.checked_sub(base.0)
    }
}

/// A peripheral's address window: `size` bytes from `base` (e.g. the SVD's `baseAddress` and
/// `addressBlock` size, emitted as one constant per instance by the SVD generator).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Window {
    /// The first address.
    pub base: Addr,
    /// The size in bytes.
    pub size: u32,
}

/// An external interrupt number (interrupt controller input line).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
pub struct IrqNum(u16);

impl IrqNum {
    /// Creates an interrupt number.
    #[must_use]
    pub const fn new(n: u16) -> Self {
        Self(n)
    }

    /// The raw number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn address_arithmetic_wraps_like_the_guest() {
        assert_eq!(Addr::new(0xFFFF_FFFF).wrapping_add(2), Addr::new(1));
        assert_eq!(Addr::new(0x0800_0000).get(), 0x0800_0000);
    }

    #[test]
    fn region_arithmetic_is_checked() {
        assert_eq!(Addr::new(0x10).checked_add(0x10), Some(Addr::new(0x20)));
        assert_eq!(Addr::new(0xFFFF_FFFF).checked_add(1), None);
    }

    #[test]
    fn offsets_are_relative_to_a_base() {
        let base = Addr::new(0x4001_3800);
        assert_eq!(Addr::new(0x4001_3804).offset_from(base), Some(4));
        assert_eq!(Addr::new(0x4001_37FC).offset_from(base), None);
    }

    #[test]
    fn irq_numbers_round_trip() {
        assert_eq!(IrqNum::new(61).get(), 61);
    }
}
