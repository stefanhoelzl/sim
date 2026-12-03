//! What the rules let stand, known before any oracle runs: the word of each fields' levels that stands, and which
//! levels of two columns some standing word can show together.

use super::{Shown, next};
use crate::format::Insn;

/// The word of each fields' levels that stands, by the levels as a number whose last field is the lowest digit.
#[derive(Debug, Default)]
pub(super) struct Standing {
    /// The levels of each field column.
    counts: Vec<usize>,
    /// The words, by the levels' number.
    words: Vec<Option<Insn>>,
}

impl Standing {
    /// None yet, of field columns of `counts` levels.
    pub(super) fn new(counts: Vec<usize>) -> Self {
        let all = counts.iter().product();
        Self {
            counts,
            words: vec![None; all],
        }
    }

    /// The number of `levels`.
    fn index(&self, levels: &[usize]) -> usize {
        levels
            .iter()
            .zip(&self.counts)
            .fold(0, |i, (&l, &n)| i * n + l)
    }

    /// Sets the word of `levels`.
    pub(super) fn set(&mut self, levels: &[usize], insn: Insn) {
        let i = self.index(levels);
        self.words[i] = Some(insn);
    }

    /// The word of `levels`, if they stand.
    pub(super) fn get(&self, levels: &[usize]) -> Option<Insn> {
        self.words.get(self.index(levels)).copied().flatten()
    }

    /// The first value `f` gives of the fields' levels that stand and their word, in the levels' order; the levels in
    /// one buffer.
    pub(super) fn find_map<T>(&self, mut f: impl FnMut(&[usize], Insn) -> Option<T>) -> Option<T> {
        let mut levels = vec![0; self.counts.len()];
        self.words.iter().find_map(|word| {
            let found = word.and_then(|insn| f(&levels, insn));
            next(&mut levels, &self.counts);
            found
        })
    }

    /// Calls `f` with each fields' levels that stand and their word, in the levels' order.
    pub(super) fn for_each(&self, mut f: impl FnMut(&[usize], Insn)) {
        self.find_map(|levels, insn| {
            f(levels, insn);
            None::<()>
        });
    }

    /// Whether no word stands.
    pub(super) fn is_empty(&self) -> bool {
        self.words.iter().all(Option::is_none)
    }
}

/// The [`Shown`] of each column some standing word has, alone and with each other column's.
#[derive(Debug, Default)]
pub(super) struct Reach {
    /// The codes of each column: a field's levels, a value's sets of edges kept, the memory's one; none of a column every
    /// word shows.
    sizes: Vec<usize>,
    /// Per column, its codes some word has.
    singles: Vec<Vec<bool>>,
    /// Per two columns, the first before the second, their codes some word has together.
    pairs: Vec<Vec<bool>>,
}

impl Reach {
    /// None yet, of columns with `sizes` codes.
    pub(super) fn new(sizes: Vec<usize>) -> Self {
        let n = sizes.len();
        let singles = sizes.iter().map(|&s| vec![false; s]).collect();
        let pairs = (0..n * n)
            .map(|k| vec![false; sizes[k / n] * sizes[k % n]])
            .collect();
        Self {
            sizes,
            singles,
            pairs,
        }
    }

    /// The code of `s`.
    const fn code(s: Shown) -> usize {
        match s {
            Shown::Level(l) => l,
            Shown::Any => 0,
            Shown::Kept(kept) => kept,
        }
    }

    /// Adds what one word shows: its columns' [`Shown`], in their order.
    pub(super) fn add(&mut self, shown: &[(usize, Shown)]) {
        let n = self.sizes.len();
        for (i, &(a, s)) in shown.iter().enumerate() {
            self.singles[a][Self::code(s)] = true;
            for &(b, t) in &shown[i + 1..] {
                self.pairs[a * n + b][Self::code(s) * self.sizes[b] + Self::code(t)] = true;
            }
        }
    }

    /// Whether some word shows the column `c` as `s`.
    pub(super) fn single(&self, c: usize, s: Shown) -> bool {
        self.singles[c].get(Self::code(s)).copied().unwrap_or(false)
    }

    /// Whether some word shows the column `a` as `s` and the later column `b` as `t`.
    pub(super) fn pair(&self, a: usize, s: Shown, b: usize, t: Shown) -> bool {
        let columns = self.sizes.len();
        let at = Self::code(s) * self.sizes[b] + Self::code(t);
        self.pairs[a * columns + b]
            .get(at)
            .copied()
            .unwrap_or(false)
    }
}
