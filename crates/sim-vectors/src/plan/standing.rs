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

    /// The levels of the number `number`.
    fn levels(&self, number: usize) -> Vec<usize> {
        let mut levels = vec![0; self.counts.len()];
        let mut rest = number;
        for (l, &n) in levels.iter_mut().zip(&self.counts).rev() {
            (*l, rest) = (rest % n, rest / n);
        }
        levels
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

    /// The first value `f` gives of the fields' levels that stand and their word, in the levels' order from the number
    /// `start` on; the levels in one buffer.
    pub(super) fn find_map<T>(
        &self,
        start: usize,
        mut f: impl FnMut(&[usize], Insn) -> Option<T>,
    ) -> Option<T> {
        let mut levels = self.levels(start);
        self.words[start..].iter().find_map(|word| {
            let found = word.and_then(|insn| f(&levels, insn));
            next(&mut levels, &self.counts);
            found
        })
    }

    /// Calls `f` with the number of each fields' levels that stand, the levels, and their word, in the levels' order.
    pub(super) fn for_each(&self, mut f: impl FnMut(usize, &[usize], Insn)) {
        let mut levels = vec![0; self.counts.len()];
        for (number, word) in self.words.iter().enumerate() {
            if let Some(insn) = *word {
                f(number, &levels, insn);
            }
            next(&mut levels, &self.counts);
        }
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
}

/// The levels of two columns some standing word shows together, and the first word, by its number, that does.
#[derive(Debug, Default)]
pub(super) struct Reach {
    /// The number of columns.
    columns: usize,
    /// The field columns, the first.
    fields: usize,
    /// The levels of a column, the most of any.
    levels: usize,
    /// Each distinct tuple the other columns show, of which there are few.
    others: Vec<Vec<Levels>>,
    /// Per tuple of the other columns, field column, and level of it: whether some word shows them together.
    seen: Vec<bool>,
    /// Per two columns, the first not after the second, and level of each: the number of the first word that shows
    /// them together.
    first: Vec<Option<usize>>,
}

impl Reach {
    /// None yet, of columns with `counts` levels, the first `fields` of them fields; a column that isn't has at most 32.
    pub(super) fn new(counts: &[usize], fields: usize) -> Self {
        let levels = counts.iter().copied().max().unwrap_or(0);
        Self {
            columns: counts.len(),
            fields,
            levels,
            others: Vec::new(),
            seen: Vec::new(),
            first: vec![None; counts.len() * counts.len() * levels * levels],
        }
    }

    /// The place of the level `x` of the column `a` with the level `y` of the column `b`.
    const fn at(&self, (a, x): (usize, usize), (b, y): (usize, usize)) -> usize {
        ((a * self.columns + b) * self.levels + x) * self.levels + y
    }

    /// Adds what the word of number `number` shows, the words in their numbers' order: the level of each field column,
    /// and the levels of each other column. The pairs of two fields are the word's own; those with another column are
    /// added once per tuple of the other columns and level of a field.
    pub(super) fn add(&mut self, number: usize, fields: &[usize], others: &[Levels]) {
        for (a, &x) in fields.iter().enumerate() {
            for (b, &y) in fields.iter().enumerate().skip(a) {
                let place = self.at((a, x), (b, y));
                self.first[place].get_or_insert(number);
            }
        }
        let tuple = self.tuple(number, others);
        for (a, &x) in fields.iter().enumerate() {
            self.with_tuple(number, tuple, (a, x));
        }
    }

    /// Adds that the level `x` of the field column `a` is shown with the tuple `tuple` of the other columns, the first
    /// time, by the word of number `number`.
    fn with_tuple(&mut self, number: usize, tuple: usize, (a, x): (usize, usize)) {
        let place = (tuple * self.fields + a) * self.levels + x;
        if std::mem::replace(&mut self.seen[place], true) {
            return;
        }
        for b in self.fields..self.columns {
            let other = self.others[tuple][b - self.fields];
            self.join(number, (a, Levels::One(x)), (b, other));
        }
    }

    /// The number of the tuple `others` of the other columns; a new one adds the pairs of its own columns, shown first
    /// by the word of number `number`.
    fn tuple(&mut self, number: usize, others: &[Levels]) -> usize {
        if let Some(tuple) = self.others.iter().position(|t| t == others) {
            return tuple;
        }
        self.others.push(others.to_vec());
        self.seen
            .resize(self.others.len() * self.fields * self.levels, false);
        for (a, &levels) in others.iter().enumerate() {
            for (b, &other) in others.iter().enumerate().skip(a) {
                self.join(number, (self.fields + a, levels), (self.fields + b, other));
            }
        }
        self.others.len() - 1
    }

    /// Adds that the word of number `number` shows the levels `levels` of the column `a` with the levels `other` of
    /// the column `b`.
    fn join(&mut self, number: usize, (a, levels): (usize, Levels), (b, other): (usize, Levels)) {
        for x in levels.iter() {
            for y in other.iter() {
                let place = self.at((a, x), (b, y));
                self.first[place].get_or_insert(number);
            }
        }
    }

    /// The number of the first word that shows the level `x` of the column `a` with the level `y` of the column `b`,
    /// not before it.
    pub(super) fn first(&self, a: usize, x: usize, b: usize, y: usize) -> Option<usize> {
        self.first[self.at((a, x), (b, y))]
    }

    /// Whether some word shows the level `x` of the column `a` with the level `y` of the column `b`, not before it.
    pub(super) fn pair(&self, a: usize, x: usize, b: usize, y: usize) -> bool {
        self.first(a, x, b, y).is_some()
    }
}
