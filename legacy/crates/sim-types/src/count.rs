//! Tick and cycle counts.

/// A tick count of one clock domain.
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
pub struct Ticks(u64);

/// A count of CPU core cycles (the core clock domain's ticks, kept distinct for the JIT budget).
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
pub struct Cycles(u64);

macro_rules! count_impl {
    ($t:ident) => {
        impl $t {
            /// Zero.
            pub const ZERO: Self = Self(0);
            /// The largest count.
            pub const MAX: Self = Self(u64::MAX);

            /// Creates a count.
            #[must_use]
            pub const fn new(n: u64) -> Self {
                Self(n)
            }

            /// The raw count.
            #[must_use]
            pub const fn get(self) -> u64 {
                self.0
            }

            /// `self + other`, or `None` on overflow.
            #[must_use]
            pub const fn checked_add(self, other: Self) -> Option<Self> {
                match self.0.checked_add(other.0) {
                    Some(n) => Some(Self(n)),
                    None => None,
                }
            }

            /// `self - other`, or `None` if `other` is larger.
            #[must_use]
            pub const fn checked_sub(self, other: Self) -> Option<Self> {
                match self.0.checked_sub(other.0) {
                    Some(n) => Some(Self(n)),
                    None => None,
                }
            }
        }
    };
}

count_impl!(Ticks);
count_impl!(Cycles);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_arithmetic_is_checked() {
        let a = Ticks::new(5);
        assert_eq!(a.get(), 5);
        assert_eq!(a.checked_add(Ticks::new(2)), Some(Ticks::new(7)));
        assert_eq!(a.checked_sub(Ticks::new(2)), Some(Ticks::new(3)));
        assert_eq!(a.checked_sub(Ticks::new(6)), None);
        assert_eq!(Ticks::new(u64::MAX).checked_add(Ticks::new(1)), None);
        assert_eq!(Ticks::ZERO.get(), 0);
        assert_eq!(Ticks::MAX.get(), u64::MAX);
    }

    #[test]
    fn cycles_arithmetic_is_checked() {
        let a = Cycles::new(5);
        assert_eq!(a.get(), 5);
        assert_eq!(a.checked_add(Cycles::new(2)), Some(Cycles::new(7)));
        assert_eq!(a.checked_sub(Cycles::new(2)), Some(Cycles::new(3)));
        assert_eq!(a.checked_sub(Cycles::new(6)), None);
        assert_eq!(Cycles::new(u64::MAX).checked_add(Cycles::new(1)), None);
        assert_eq!(Cycles::ZERO.get(), 0);
        assert_eq!(Cycles::MAX.get(), u64::MAX);
    }
}
