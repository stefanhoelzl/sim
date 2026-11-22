//! [`Columns`]: per word of a row, the members (memos, cache entries) whose read mask has a bit in it, kept for the
//! words read only, so a drain visits the readers of the written words and no other.

/// Per word of a row: a set of members (by index) whose mask has a bit in the word, for the words some member
/// read. A word gets its set at its first read, and keeps it (growth only, no allocation once warm).
#[derive(Clone, Debug, Default)]
pub(crate) struct Columns {
    /// Per word: [`Columns::NONE`], or the index of its set in `pool`.
    col_of: Vec<u32>,
    /// `groups` words per set: bit `m % 64` of word `m / 64` for member `m`.
    pool: Vec<u64>,
    groups: usize,
}

impl Columns {
    const NONE: u32 = u32::MAX;

    /// The members of word `w`, `groups` words; empty for a word no member read.
    #[inline]
    pub(crate) fn of(&self, w: u32) -> &[u64] {
        match self.col_of.get(w as usize) {
            Some(&c) if c != Self::NONE => self.set(c),
            _ => &[],
        }
    }

    /// The words some member read, each with its members (`groups` words, as [`Columns::of`]).
    pub(crate) fn words(&self) -> impl Iterator<Item = (u32, &[u64])> + '_ {
        self.col_of
            .iter()
            .zip(0_u32..)
            .filter(|&(&c, _)| c != Self::NONE)
            .map(|(&c, w)| (w, self.set(c)))
    }

    /// The set at index `c` of `pool`.
    #[inline]
    fn set(&self, c: u32) -> &[u64] {
        let start = c as usize * self.groups;
        &self.pool[start..start + self.groups]
    }

    /// Adds member `m` to word `w`.
    pub(crate) fn insert(&mut self, w: u32, m: usize) {
        if m / 64 >= self.groups {
            self.regroup(m / 64 + 1);
        }
        let c = self.column(w);
        self.pool[c * self.groups + m / 64] |= 1 << (m % 64);
    }

    /// Removes member `m` from word `w`.
    pub(crate) fn remove(&mut self, w: u32, m: usize) {
        if let Some(&c) = self.col_of.get(w as usize)
            && c != Self::NONE
            && m / 64 < self.groups
        {
            self.pool[c as usize * self.groups + m / 64] &= !(1 << (m % 64));
        }
    }

    /// Removes every member, keeping the words' sets.
    pub(crate) fn clear(&mut self) {
        self.pool.fill(0);
    }

    /// The index of word `w`'s set, made at its first use.
    fn column(&mut self, w: u32) -> usize {
        let w = w as usize;
        if w >= self.col_of.len() {
            self.col_of.resize(w + 1, Self::NONE);
        }
        if self.col_of[w] == Self::NONE {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a set per word of a row, below 2^26"
            )]
            let next = (self.pool.len() / self.groups) as u32;
            self.col_of[w] = next;
            self.pool.resize(self.pool.len() + self.groups, 0);
        }
        self.col_of[w] as usize
    }

    /// Makes each set `groups` words, keeping its members.
    fn regroup(&mut self, groups: usize) {
        let sets = self.pool.len().checked_div(self.groups).unwrap_or(0);
        let mut pool = vec![0; sets * groups];
        for (s, old) in self.pool.chunks(self.groups.max(1)).enumerate() {
            pool[s * groups..s * groups + old.len()].copy_from_slice(old);
        }
        self.pool = pool;
        self.groups = groups;
    }
}

/// The members among `bits` (group `g` of a set: member `g * 64 + b` for bit `b`) whose mask in `masks` overlaps the
/// bits `d` of word `w`, as bits of the group, and the bits of `d` that their masks have.
#[inline]
pub(crate) fn overlapping(
    masks: &[Vec<(u32, u64)>],
    g: usize,
    mut bits: u64,
    (w, d): (u32, u64),
) -> (u64, u64) {
    let (mut hit, mut read) = (0, 0);
    while bits != 0 {
        let b = bits.trailing_zeros();
        bits &= bits - 1;
        let overlap = word_in(&masks[g * 64 + b as usize], w) & d;
        if overlap != 0 {
            hit |= 1 << b;
            read |= overlap;
        }
    }
    (hit, read)
}

/// The bits of word `w` in the sorted (word, bits) list `mask`.
#[inline]
pub(crate) fn word_in(mask: &[(u32, u64)], w: u32) -> u64 {
    mask.binary_search_by_key(&w, |&(k, _)| k)
        .map_or(0, |i| mask[i].1)
}

/// ORs `bits` into word `w` of the sorted (word, bits) list `mask`.
pub(crate) fn add_to(mask: &mut Vec<(u32, u64)>, w: u32, bits: u64) {
    match mask.binary_search_by_key(&w, |&(k, _)| k) {
        Ok(i) => mask[i].1 |= bits,
        Err(i) => mask.insert(i, (w, bits)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_lists_its_members_and_more_members_regroup_the_sets() {
        let mut cols = Columns::default();
        assert_eq!(cols.of(3), [0_u64; 0]);
        cols.insert(3, 1);
        cols.insert(0, 2);
        assert_eq!(cols.of(3), [0b10]);
        cols.insert(3, 130);
        assert_eq!(cols.of(3), [0b10, 0, 1 << 2], "three groups now");
        assert_eq!(cols.of(0), [0b100, 0, 0]);
        cols.remove(3, 1);
        cols.remove(3, 900);
        cols.remove(9, 1);
        assert_eq!(cols.of(3), [0, 0, 1 << 2]);
        cols.clear();
        assert_eq!(cols.of(3), [0, 0, 0]);
        assert_eq!(cols.of(1), [0_u64; 0]);
    }

    #[test]
    fn the_words_are_those_some_member_read_in_order() {
        let mut cols = Columns::default();
        cols.insert(3, 1);
        cols.insert(0, 2);
        let words: Vec<_> = cols.words().map(|(w, s)| (w, s.to_vec())).collect();
        assert_eq!(
            words,
            [(0, vec![0b100]), (3, vec![0b10])],
            "word 1 and 2: no set"
        );
    }

    #[test]
    fn the_overlapping_members_give_the_changed_bits_their_masks_have() {
        let masks = vec![vec![(0, 0b0011)], vec![(0, 0b0110)], vec![(1, 0b1000)]];
        assert_eq!(overlapping(&masks, 0, 0b111, (0, 0b1010)), (0b011, 0b0010));
        assert_eq!(overlapping(&masks, 0, 0b111, (0, 0b1000)), (0, 0));
        assert_eq!(
            overlapping(&masks, 0, 0b110, (0, u64::MAX)),
            (0b010, 0b0110)
        );
    }

    #[test]
    fn a_sorted_mask_finds_and_adds_its_words() {
        let mut mask = vec![];
        add_to(&mut mask, 4, 1);
        add_to(&mut mask, 1, 2);
        add_to(&mut mask, 4, 4);
        assert_eq!(mask, [(1, 2), (4, 5)]);
        assert_eq!((word_in(&mask, 4), word_in(&mask, 2)), (5, 0));
    }
}
