//! A fixed-size set of small indices (slots, ports) as bits, iterated in index order on the live set.

/// A set of the indices `0..len` as one bit each (`Vec<u64>`).
///
/// [`BitSet::next`] finds the first member at or
/// after an index on the set as it is now, so a walk that adds members ahead of its position visits them in the
/// same walk. The default is the empty set of `0..0`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BitSet {
    words: Vec<u64>,
    len: usize,
}

impl BitSet {
    /// The empty set of `0..len`.
    #[must_use]
    pub fn new(len: usize) -> Self {
        Self {
            words: vec![0; len.div_ceil(64)],
            len,
        }
    }

    /// The set of all of `0..len`.
    #[must_use]
    pub fn full(len: usize) -> Self {
        let mut set = Self::new(len);
        for i in 0..len {
            set.insert(i);
        }
        set
    }

    /// The set of the indices in `0..len` for which `member` holds.
    #[must_use]
    pub fn from_fn(len: usize, mut member: impl FnMut(usize) -> bool) -> Self {
        let mut set = Self::new(len);
        for i in (0..len).filter(|&i| member(i)) {
            set.insert(i);
        }
        set
    }

    /// The size of the index range (`0..len`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether no index is a member.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|&w| w == 0)
    }

    /// Whether `i` is a member (`false` beyond the range).
    #[must_use]
    pub fn contains(&self, i: usize) -> bool {
        self.words
            .get(i / 64)
            .is_some_and(|w| w & (1 << (i % 64)) != 0)
    }

    /// Whether any of the `len` indices from `start` is a member (`false` beyond the range).
    #[must_use]
    pub fn any_in(&self, start: usize, len: usize) -> bool {
        let end = start + len;
        let mut from = start;
        while from < end {
            let word = from / 64;
            let to = end.min((word + 1) * 64);
            let mask = (u64::MAX >> (64 - (to - from))) << (from % 64);
            if self.words.get(word).is_some_and(|w| w & mask != 0) {
                return true;
            }
            from = to;
        }
        false
    }

    /// Adds `i`; whether it was a member before.
    ///
    /// # Panics
    /// If `i` is beyond the range.
    pub fn insert(&mut self, i: usize) -> bool {
        // invariant-not-enforced: bitset-in-range
        assert!(
            i < self.len,
            "index {i} beyond the set's range {}",
            self.len
        );
        let bit = 1 << (i % 64);
        let word = &mut self.words[i / 64];
        let was = *word & bit != 0;
        *word |= bit;
        was
    }

    /// Removes `i` (nothing beyond the range).
    pub fn remove(&mut self, i: usize) {
        if let Some(word) = self.words.get_mut(i / 64) {
            *word &= !(1 << (i % 64));
        }
    }

    /// Removes every member.
    pub fn clear(&mut self) {
        self.words.fill(0);
    }

    /// The members as words: index `i` is bit `i % 64` of word `i / 64`.
    #[must_use]
    pub fn words(&self) -> &[u64] {
        &self.words
    }

    /// Makes word `w` of the set `word(w)`, for each word; bits beyond the range are dropped.
    #[inline]
    pub fn fill_with(&mut self, mut word: impl FnMut(usize) -> u64) {
        let tail = self.len % 64;
        let last = self.words.len().wrapping_sub(1);
        for (w, v) in self.words.iter_mut().enumerate() {
            let bits = word(w);
            *v = if w == last && tail != 0 {
                bits & ((1 << tail) - 1)
            } else {
                bits
            };
        }
    }

    /// The members in index order, word by word (of the set as it is when the walk starts).
    #[inline]
    #[must_use]
    pub fn iter(&self) -> Members<'_> {
        Members::over(&self.words)
    }

    /// Whether `self` and `other` have a member in common.
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.words.iter().zip(&other.words).any(|(a, b)| a & b != 0)
    }

    /// The first member at or after `from`.
    #[must_use]
    pub fn next(&self, from: usize) -> Option<usize> {
        let mut w = from / 64;
        let mut word = self.words.get(w)? & (u64::MAX << (from % 64));
        loop {
            if word != 0 {
                return Some(w * 64 + word.trailing_zeros() as usize);
            }
            w += 1;
            word = *self.words.get(w)?;
        }
    }
}

impl<'a> IntoIterator for &'a BitSet {
    type Item = usize;
    type IntoIter = Members<'a>;

    #[inline]
    fn into_iter(self) -> Members<'a> {
        self.iter()
    }
}

/// The members of a [`BitSet`] in index order ([`BitSet::iter`], `&set` in a `for` loop).
#[derive(Clone, Debug)]
pub struct Members<'a> {
    /// The words not loaded yet.
    words: &'a [u64],
    /// The members of the loaded word not returned yet.
    bits: u64,
    /// The index of the loaded word's bit 0.
    base: usize,
    /// The index of the next word's bit 0.
    next_base: usize,
}

impl<'a> Members<'a> {
    /// The members of the bits in `words` (bit `i` of word `w` is index `64 * w + i`), in index order: the
    /// iterator of a fixed-size set kept as words.
    ///
    /// ```
    /// use sim_types::Members;
    ///
    /// let words = [1 << 3, 1 << 1];
    /// assert_eq!(Members::over(&words).collect::<Vec<_>>(), [3, 65]);
    /// ```
    #[inline]
    #[must_use]
    pub const fn over(words: &'a [u64]) -> Self {
        Members {
            words,
            bits: 0,
            base: 0,
            next_base: 0,
        }
    }
}

impl Iterator for Members<'_> {
    type Item = usize;

    #[inline]
    fn next(&mut self) -> Option<usize> {
        while self.bits == 0 {
            let (&word, rest) = self.words.split_first()?;
            (self.words, self.bits, self.base) = (rest, word, self.next_base);
            self.next_base += 64;
        }
        let member = self.base + self.bits.trailing_zeros() as usize;
        self.bits &= self.bits - 1;
        Some(member)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Members 3, 64 and 129 of `0..130`.
    fn three() -> BitSet {
        let mut set = BitSet::new(130);
        assert!(set.is_empty());
        assert_eq!((set.len(), set.next(0)), (130, None));
        assert!(!set.insert(3));
        assert!(set.insert(3), "already a member");
        set.insert(64);
        set.insert(129);
        set
    }

    #[test]
    fn a_range_holds_a_member_when_it_holds_a_member() {
        let set = three();
        assert!(set.any_in(0, 4), "3 at its end");
        assert!(!set.any_in(0, 3), "ends before 3");
        assert!(!set.any_in(4, 60), "between 3 and 64");
        assert!(set.any_in(60, 10), "64 in the next word");
        assert!(set.any_in(3, 200), "spans three words, beyond the range");
        assert!(set.any_in(100, 100), "129, beyond-range tail ignored");
        assert!(!set.any_in(130, 5), "beyond the range");
        assert!(!set.any_in(65, 0), "empty range");
    }

    #[test]
    fn members_are_found_in_index_order() {
        let set = three();
        assert_eq!(set.next(0), Some(3));
        assert_eq!(set.next(4), Some(64));
        assert_eq!(set.next(65), Some(129));
        assert_eq!(
            (set.next(130), set.next(500)),
            (None, None),
            "beyond the range"
        );
        assert!(set.contains(64) && !set.contains(65) && !set.contains(500));
    }

    #[test]
    fn a_walk_finds_the_members_added_ahead_of_it() {
        let mut set = three();
        let mut walked = Vec::new();
        let mut from = 0;
        while let Some(i) = set.next(from) {
            if i == 3 {
                set.insert(100);
            }
            walked.push(i);
            from = i + 1;
        }
        assert_eq!(walked, [3, 64, 100, 129], "a member added ahead is walked");
        set.clear();
        assert!(set.is_empty());
    }

    #[test]
    fn full_and_filtered_sets() {
        assert_eq!(BitSet::full(70), BitSet::from_fn(70, |_| true));
        let even = BitSet::from_fn(5, |i| i % 2 == 0);
        assert_eq!((0..5).filter(|&i| even.contains(i)).count(), 3);
        assert!(BitSet::new(0).is_empty());
    }

    #[test]
    fn members_iterate_in_index_order() {
        assert_eq!(three().iter().collect::<Vec<_>>(), [3, 64, 129]);
        let set = three();
        let mut members = Vec::new();
        for m in &set {
            members.push(m);
        }
        assert_eq!(members, [3, 64, 129], "`&set` in a `for` loop");
        assert_eq!(BitSet::new(130).iter().next(), None);
        assert_eq!(BitSet::new(0).iter().next(), None);
    }

    #[test]
    fn sets_intersect_where_they_share_a_member() {
        let set = three();
        let mut other = BitSet::new(130);
        assert!(!set.intersects(&other), "empty");
        other.insert(65);
        assert!(!set.intersects(&other), "a neighbor only");
        other.insert(129);
        assert!(set.intersects(&other) && other.intersects(&set));
        assert!(!set.intersects(&BitSet::new(0)), "a shorter range");
    }

    #[test]
    fn removed_members_are_gone() {
        let mut set = three();
        set.remove(64);
        set.remove(65);
        set.remove(500);
        assert_eq!((set.next(4), set.contains(64)), (Some(129), false));
        assert!(set.contains(3) && set.contains(129), "others stay");
    }

    #[test]
    #[should_panic(expected = "beyond the set's range")]
    fn an_index_beyond_the_range_is_refused() {
        BitSet::new(2).insert(2);
    }

    #[test]
    fn a_set_filled_word_by_word_drops_the_bits_beyond_its_range() {
        let mut set = three();
        assert_eq!(set.words(), [1 << 3, 1, 2]);
        set.fill_with(|w| [5, 0, u64::MAX][w]);
        assert_eq!(set.iter().collect::<Vec<_>>(), [0, 2, 128, 129]);
        let mut whole = BitSet::new(64);
        whole.fill_with(|_| u64::MAX);
        assert_eq!(whole.iter().count(), 64);
    }
}
