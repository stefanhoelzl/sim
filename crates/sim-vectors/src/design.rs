//! The covering designs of level counts: rows of a level of each column in which every pair of levels of every two
//! columns stands.
//!
//! The orthogonal array of GF(q), where it has a column for each, or a greedy design whose ties go
//! the same way every time, whichever has fewer rows once the rows that only repeat pairs are dropped. A design
//! depends on the counts alone, so a change of which words stand changes which rows stand, not the rows.

use crate::items::Pair;

/// The orders q of the fields GF(q) the arrays are built over: primes and powers of two up to 16.
const ORDERS: [usize; 9] = [2, 3, 4, 5, 7, 8, 11, 13, 16];

/// The rows of `counts`: no column, one empty row; one column, a row per level.
#[must_use]
pub fn design(counts: &[usize]) -> Vec<Vec<usize>> {
    match counts {
        [] => return vec![Vec::new()],
        [n] => return (0..*n).map(|l| vec![l]).collect(),
        _ => {}
    }
    let most = counts.iter().copied().max().unwrap_or(1);
    let arrays = ORDERS
        .iter()
        .filter(|&&q| q >= most && counts.len() <= q + 1)
        .map(|&q| prune(orthogonal(q, counts)));
    arrays.fold(prune(greedy(counts)), |best, rows| {
        if rows.len() <= best.len() { rows } else { best }
    })
}

/// The pairs `row` holds.
pub fn pairs_of(row: &[usize]) -> impl Iterator<Item = Pair> + '_ {
    row.iter().enumerate().flat_map(move |(i, &a)| {
        row.iter()
            .enumerate()
            .skip(i + 1)
            .map(move |(j, &b)| (i, a, j, b))
    })
}

/// `a` times `b` in GF(q): the polynomials of GF(4), GF(8), and GF(16), else modulo the prime q.
fn times(q: usize, a: usize, b: usize) -> usize {
    let (polynomial, bits) = match q {
        4 => (0b111, 2),
        8 => (0b1011, 3),
        16 => (0b1_0011, 4),
        _ => return a * b % q,
    };
    let mut r = (0..bits)
        .filter(|i| b >> i & 1 == 1)
        .fold(0, |r, i| r ^ a << i);
    for i in (bits..2 * bits).rev() {
        if r >> i & 1 == 1 {
            r ^= polynomial << (i - bits);
        }
    }
    r
}

/// `a` plus `b` in GF(q).
const fn plus(q: usize, a: usize, b: usize) -> usize {
    if q.is_power_of_two() {
        a ^ b
    } else {
        (a + b) % q
    }
}

/// The rows (a, b) of GF(q) x GF(q): the column j < q holds a + j b, the column q holds b, so that every two columns
/// hold every pair exactly once; a column of fewer levels takes the level modulo its count.
fn orthogonal(q: usize, counts: &[usize]) -> Vec<Vec<usize>> {
    let row = |a: usize, b: usize| {
        let level = |(j, &n): (usize, &usize)| {
            let v = if j == q {
                b
            } else {
                plus(q, a, times(q, j, b))
            };
            v % n
        };
        counts.iter().enumerate().map(level).collect()
    };
    (0..q)
        .flat_map(|a| (0..q).map(move |b| (a, b)))
        .map(|(a, b)| row(a, b))
        .collect()
}

/// Rows until every pair stands: each begins with the first pair still missing, and each other column takes the level
/// that adds the most missing pairs, the first from the row's number on where several do.
fn greedy(counts: &[usize]) -> Vec<Vec<usize>> {
    let mut missing = Grid::new(counts, true);
    let mut out: Vec<Vec<usize>> = Vec::new();
    // Pairs are only ever removed, so the first one missing only moves forward.
    let mut first = 0;
    while let Some(at) = missing.find(first, |&m| m) {
        first = at;
        let (c1, l1, c2, l2) = missing.pair(at);
        let mut row = vec![usize::MAX; counts.len()];
        (row[c1], row[c2]) = (l1, l2);
        for c in (0..counts.len()).filter(|&c| c != c1 && c != c2) {
            let start = out.len() % counts[c];
            let levels = (0..counts[c]).map(|k| (start + k) % counts[c]);
            // The first of the best: `max_by_key` keeps the last, so the gains are compared reversed.
            row[c] = levels
                .rev()
                .max_by_key(|&l| gain(&row, c, l, &missing))
                .unwrap_or(0);
        }
        for pair in pairs_of(&row) {
            *missing.at(pair) = false;
        }
        out.push(row);
    }
    out
}

/// The missing pairs the level `l` of the column `c` adds to the levels of `row` chosen so far.
fn gain(row: &[usize], c: usize, l: usize, missing: &Grid<bool>) -> usize {
    let pair = |d: usize, m: usize| if d < c { (d, m, c, l) } else { (c, l, d, m) };
    row.iter()
        .enumerate()
        .filter(|&(d, &m)| d != c && m != usize::MAX && missing.get(pair(d, m)))
        .count()
}

/// `rows` without those whose every pair another row holds too, the last looked at first.
fn prune(rows: Vec<Vec<usize>>) -> Vec<Vec<usize>> {
    let mut counts: Vec<usize> = Vec::new();
    for row in &rows {
        counts.resize(row.len(), 0);
        counts
            .iter_mut()
            .zip(row)
            .for_each(|(n, &l)| *n = (*n).max(l + 1));
    }
    let mut seen = Grid::new(&counts, 0usize);
    for row in &rows {
        for pair in pairs_of(row) {
            *seen.at(pair) += 1;
        }
    }
    let mut keep = vec![true; rows.len()];
    for (i, row) in rows.iter().enumerate().rev() {
        if pairs_of(row).all(|p| seen.get(p) > 1) {
            keep[i] = false;
            for pair in pairs_of(row) {
                *seen.at(pair) -= 1;
            }
        }
    }
    rows.into_iter()
        .zip(keep)
        .filter_map(|(row, k)| k.then_some(row))
        .collect()
}

/// A value for each pair of levels of two columns, dense, in the order of the pairs (c1, l1, c2, l2).
#[derive(Debug)]
struct Grid<T> {
    /// The levels of each column.
    counts: Vec<usize>,
    /// The levels of the columns before each column, and of all of them last.
    before: Vec<usize>,
    /// Where the pairs of each first column begin, and their end last.
    starts: Vec<usize>,
    /// The value of each pair.
    values: Vec<T>,
}

impl<T: Copy> Grid<T> {
    /// `value` for each pair of levels of the columns of `counts`.
    fn new(counts: &[usize], value: T) -> Self {
        let before = sums(counts.iter().copied());
        let total = before[counts.len()];
        let starts = sums((0..counts.len()).map(|c| counts[c] * (total - before[c + 1])));
        let len = starts[counts.len()];
        Self {
            counts: counts.to_vec(),
            before,
            starts,
            values: vec![value; len],
        }
    }

    /// The levels of the columns after `c1`, which each of its levels pairs with.
    fn after(&self, c1: usize) -> usize {
        self.before[self.counts.len()] - self.before[c1 + 1]
    }

    /// The place of `pair`.
    fn index(&self, (c1, l1, c2, l2): Pair) -> usize {
        self.starts[c1] + l1 * self.after(c1) + self.before[c2] - self.before[c1 + 1] + l2
    }

    /// The pair at the place `i`.
    fn pair(&self, i: usize) -> Pair {
        let c1 = self.starts.partition_point(|&s| s <= i) - 1;
        let within = i - self.starts[c1];
        let (l1, offset) = (
            within / self.after(c1),
            within % self.after(c1) + self.before[c1 + 1],
        );
        let c2 = self.before.partition_point(|&b| b <= offset) - 1;
        (c1, l1, c2, offset - self.before[c2])
    }

    /// The value of `pair`.
    fn get(&self, pair: Pair) -> T {
        self.values[self.index(pair)]
    }

    /// The value of `pair`, to change.
    fn at(&mut self, pair: Pair) -> &mut T {
        let i = self.index(pair);
        &mut self.values[i]
    }

    /// The first place from `from` on whose value `f` takes.
    fn find(&self, from: usize, f: impl Fn(&T) -> bool) -> Option<usize> {
        self.values[from..].iter().position(f).map(|k| from + k)
    }
}

/// 0 and the running sums of `items`.
fn sums(items: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut out = vec![0];
    for n in items {
        out.push(out[out.len() - 1] + n);
    }
    out
}

#[cfg(test)]
mod tests;
