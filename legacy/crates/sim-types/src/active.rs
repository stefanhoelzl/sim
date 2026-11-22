//! The set of active exceptions of a core, for the profiler (profiling.md "Roots").

use crate::bits::Members;

/// Words of 64 exception bits: the architectural 512 exception numbers.
const WORDS: usize = 8;

/// The exceptions that are active (running or preempted) at an instant: one bit per exception number. A plain
/// array, so that reading it twice per core event costs no allocation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActiveSet {
    words: [u64; WORDS],
}

impl ActiveSet {
    /// The set of the bits in `words`: exception `n` is bit `n % 32` of word `n / 32`.
    #[must_use]
    pub fn from_words(words: [u32; WORDS * 2]) -> ActiveSet {
        ActiveSet {
            words: std::array::from_fn(|i| {
                u64::from(words[2 * i]) | u64::from(words[2 * i + 1]) << 32
            }),
        }
    }

    /// Whether exception `n` is in the set.
    #[must_use]
    pub fn contains(&self, n: u16) -> bool {
        self.words
            .get(usize::from(n) / 64)
            .is_some_and(|w| w >> (n % 64) & 1 == 1)
    }

    /// The exceptions in `self` that are not in `other`.
    #[must_use]
    pub fn minus(&self, other: &ActiveSet) -> ActiveSet {
        ActiveSet {
            words: std::array::from_fn(|i| self.words[i] & !other.words[i]),
        }
    }

    /// The exception numbers in the set, ascending.
    #[must_use]
    pub fn iter(&self) -> Members<'_> {
        Members::over(&self.words)
    }
}

impl<'a> IntoIterator for &'a ActiveSet {
    type Item = usize;
    type IntoIter = Members<'a>;

    fn into_iter(self) -> Members<'a> {
        self.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exception_n_is_bit_n_of_the_words_and_the_difference_keeps_what_the_other_lacks() {
        let mut words = [0_u32; WORDS * 2];
        words[0] = 1 << 15 | 1 << 3;
        words[1] = 1 << 29;
        words[15] = 1 << 31;
        let all = ActiveSet::from_words(words);
        assert_eq!(all.iter().collect::<Vec<_>>(), [3, 15, 61, 511]);
        let mut looped = Vec::new();
        for n in &all {
            looped.push(n);
        }
        assert_eq!(looped, [3, 15, 61, 511]);
        words[0] = 1 << 3;
        words[1] = 0;
        let some = ActiveSet::from_words(words);
        assert_eq!(all.minus(&some).iter().collect::<Vec<_>>(), [15, 61]);
        assert_eq!(some.minus(&all).iter().count(), 0);
        assert!(all.contains(61) && all.contains(511) && !all.contains(62) && !all.contains(512));
        assert_eq!(ActiveSet::default().iter().count(), 0);
    }
}
