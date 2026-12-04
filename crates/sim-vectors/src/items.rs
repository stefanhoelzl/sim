//! The pairs of levels of two columns, which an encoding's rows cover.

/// A pair of levels of two columns: the first column and its level, the second and its.
pub type Pair = (usize, usize, usize, usize);

/// Every pair of levels of two columns with `counts` levels.
pub fn pairs(counts: &[usize]) -> impl Iterator<Item = Pair> {
    let columns = || counts.iter().copied().enumerate();
    columns()
        .flat_map(move |(c1, n1)| columns().skip(c1 + 1).map(move |(c2, n2)| (c1, n1, c2, n2)))
        .flat_map(|(c1, n1, c2, n2)| {
            (0..n1).flat_map(move |l1| (0..n2).map(move |l2| (c1, l1, c2, l2)))
        })
}

#[cfg(test)]
pub(crate) mod tests;
