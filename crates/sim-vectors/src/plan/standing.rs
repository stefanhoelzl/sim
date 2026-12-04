//! What the rules let stand, known before any oracle runs: the word of each fields' levels that stands, and which
//! levels of two columns some standing word can show together.

use super::next;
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

/// The levels of a column that a word shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Levels {
    /// The one of a field, of any number.
    One(usize),
    /// A set of the levels below 32, a bit each.
    Set(u32),
}

impl Levels {
    /// The levels.
    pub(super) fn iter(self) -> impl Iterator<Item = usize> {
        let (first, mut left) = match self {
            Self::One(level) => (level, 1),
            Self::Set(set) => (0, set),
        };
        std::iter::from_fn(move || {
            let place = (left != 0).then_some(first + left.trailing_zeros() as usize);
            left &= left.wrapping_sub(1);
            place
        })
    }

    /// The word of 32 levels its levels are in, and their bits there.
    const fn word(self) -> (usize, u32) {
        match self {
            Self::One(level) => (level / 32, 1 << (level % 32)),
            Self::Set(set) => (0, set),
        }
    }
}

/// The levels of two columns some standing word shows together.
#[derive(Debug, Default)]
pub(super) struct Reach {
    /// The number of columns.
    columns: usize,
    /// The field columns, the first.
    fields: usize,
    /// The levels of a column, the most of any, and the words of 32 they take.
    levels: usize,
    words: usize,
    /// What the last word showed of the other columns, which many words in a row share.
    last: Vec<Levels>,
    /// Per two columns, the first not after the second, and level of the first: the second's levels, a bit each.
    pairs: Vec<u32>,
}

impl Reach {
    /// None yet, of columns with `counts` levels, the first `fields` of them fields; a column that isn't has at most 32.
    pub(super) fn new(counts: &[usize], fields: usize) -> Self {
        let levels = counts.iter().copied().max().unwrap_or(0);
        let words = levels.div_ceil(32);
        Self {
            columns: counts.len(),
            fields,
            levels,
            words,
            last: Vec::new(),
            pairs: vec![0; counts.len() * counts.len() * levels * words],
        }
    }

    /// The place of the columns `a` and `b` and the level `x` of `a`.
    const fn at(&self, a: usize, b: usize, x: usize) -> usize {
        ((a * self.columns + b) * self.levels + x) * self.words
    }

    /// Adds what one word shows: its columns' levels.
    pub(super) fn add(&mut self, shown: &[Levels]) {
        let others = &shown[self.fields..];
        let firsts = if self.last == others {
            self.fields
        } else {
            self.last = others.to_vec();
            shown.len()
        };
        for (a, &levels) in shown[..firsts].iter().enumerate() {
            for (b, &other) in shown.iter().enumerate().skip(a) {
                let (word, bits) = other.word();
                let (start, step) = (self.at(a, b, 0) + word, self.words);
                levels
                    .iter()
                    .for_each(|x| self.pairs[start + x * step] |= bits);
            }
        }
    }

    /// Whether some word shows the level `x` of the column `a` with the level `y` of the column `b`, not before it.
    pub(super) fn pair(&self, a: usize, x: usize, b: usize, y: usize) -> bool {
        self.pairs[self.at(a, b, x) + y / 32] >> (y % 32) & 1 == 1
    }
}
