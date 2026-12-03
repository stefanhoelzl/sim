//! The tests of the covering designs.

use super::*;
use crate::items::pairs;
use std::collections::BTreeSet;

/// The pairs of `counts` that no row of `rows` holds.
fn missing(counts: &[usize], rows: &[Vec<usize>]) -> BTreeSet<(usize, usize, usize, usize)> {
    let mut left: BTreeSet<_> = pairs(counts).collect();
    for row in rows {
        for (i, &a) in row.iter().enumerate() {
            for (j, &b) in row.iter().enumerate().skip(i + 1) {
                left.remove(&(i, a, j, b));
            }
        }
    }
    left
}

/// Level counts of the encodings: registers of 8 and 16 levels, values of 8, a shift's 8 types, bits, flags.
const COUNTS: [&[usize]; 9] = [
    &[16, 16, 8, 8, 2],
    &[16, 16, 16, 8, 8, 8, 2],
    &[2, 16, 16, 16, 8, 8, 8, 8, 2],
    &[8, 8, 8, 8, 8, 2],
    &[5, 2, 16, 16, 8, 2],
    &[14, 16],
    &[3, 3, 3, 2, 2],
    &[16, 2, 2],
    &[2, 2],
];

#[test]
fn every_pair_of_every_two_columns_is_in_a_row() {
    for counts in COUNTS {
        let rows = design(counts);
        assert_eq!(missing(counts, &rows), BTreeSet::new(), "{counts:?}");
        let levels = |row: &Vec<usize>| row.iter().zip(counts).all(|(l, n)| l < n);
        assert!(rows.iter().all(levels), "{counts:?}");
    }
}

#[test]
fn one_column_has_a_row_per_level_and_none_a_row() {
    assert_eq!(design(&[3]), [[0], [1], [2]]);
    assert_eq!(design(&[]), [Vec::<usize>::new()]);
}

/// Two columns of 16 levels need 256 rows; the orthogonal array of GF(16) holds up to 17 such columns in them.
#[test]
fn the_orthogonal_array_holds_seventeen_columns_of_sixteen_levels_in_256_rows() {
    for n in [2, 5, 17] {
        assert_eq!(design(&vec![16; n]).len(), 256, "{n}");
    }
    assert_eq!(design(&[8, 8, 8, 8]).len(), 64);
}

/// Each pair exactly once: the array of GF(q) for a prime and a power of two.
#[test]
fn an_orthogonal_array_has_each_pair_exactly_once() {
    for (q, k) in [(4, 5), (5, 6), (8, 9), (16, 17)] {
        let rows = orthogonal(q, &vec![q; k]);
        assert_eq!(rows.len(), q * q);
        for i in 0..k {
            for j in i + 1..k {
                let seen: BTreeSet<(usize, usize)> = rows.iter().map(|r| (r[i], r[j])).collect();
                assert_eq!(seen.len(), q * q, "q {q} columns {i} {j}");
            }
        }
    }
}

/// Where the array has more rows than the greedy design, the greedy one is taken, and the other way round.
#[test]
fn the_smaller_design_is_taken() {
    let counts = [16, 2, 2, 2];
    let greedy_rows = prune(greedy(&counts));
    assert!(greedy_rows.len() < 256);
    assert_eq!(design(&counts).len(), greedy_rows.len());
    let wide = [16; 6];
    assert!(prune(greedy(&wide)).len() > 256);
    assert_eq!(design(&wide).len(), 256);
}

#[test]
fn a_design_is_the_same_every_time() {
    for counts in COUNTS {
        assert_eq!(design(counts), design(counts), "{counts:?}");
    }
}

/// A pruned row holds a pair no other row holds; the rows that only repeat pairs go.
#[test]
fn pruning_drops_the_rows_whose_pairs_the_others_hold() {
    let rows = vec![vec![0, 0], vec![0, 1], vec![1, 0], vec![1, 1], vec![0, 0]];
    assert_eq!(prune(rows), [[0, 0], [0, 1], [1, 0], [1, 1]]);
    let counts = [5, 5, 5];
    let pruned = prune(orthogonal(5, &counts));
    assert_eq!(missing(&counts, &pruned), BTreeSet::new());
}

/// The arithmetic of GF(2^k) by its polynomials: x times x^(k-1) is the polynomial's low part.
#[test]
fn the_fields_multiply_by_their_polynomials() {
    assert_eq!(times(4, 2, 2), 3);
    assert_eq!(times(8, 2, 4), 0b011);
    assert_eq!(times(16, 2, 8), 0b0011);
    assert_eq!(times(5, 3, 4), 2);
    assert_eq!(plus(8, 5, 3), 6);
    assert_eq!(plus(7, 5, 3), 1);
    for q in [4, 8, 16] {
        // Every element but 0 has an inverse.
        for a in 1..q {
            assert!((1..q).any(|b| times(q, a, b) == 1), "{q} {a}");
        }
    }
}

/// The greedy design takes the level that adds the most missing pairs, the first of the best from the row's number
/// on: three columns of two levels in the 4 rows of the smallest design, the same rows every time.
#[test]
fn the_greedy_design_takes_the_best_level_first() {
    assert_eq!(
        greedy(&[2, 2, 2]),
        [[0, 0, 0], [0, 1, 1], [1, 0, 1], [1, 1, 0]]
    );
    for (counts, most) in [
        (&[3, 3, 3, 3][..], 12),
        (&[2; 6][..], 8),
        (&[4, 4, 2, 2, 2][..], 20),
    ] {
        let rows = greedy(counts);
        assert_eq!(missing(counts, &rows), BTreeSet::new(), "{counts:?}");
        assert!(rows.len() <= most, "{counts:?}: {}", rows.len());
    }
}

/// The gain of a level: the missing pairs it makes with the levels chosen so far, not with the column itself or one
/// not chosen yet.
#[test]
fn a_levels_gain_counts_the_missing_pairs_it_makes() {
    let grid = |missing: &[Pair]| {
        let mut grid = Grid::new(&[2, 2, 2, 2], false);
        for &pair in missing {
            *grid.at(pair) = true;
        }
        grid
    };
    let missing = grid(&[(0, 1, 2, 0), (1, 0, 2, 0), (0, 0, 2, 1)]);
    let row = [1, 0, usize::MAX, usize::MAX];
    assert_eq!(gain(&row, 2, 0, &missing), 2);
    assert_eq!(gain(&row, 2, 1, &missing), 0);
    let later = [usize::MAX, usize::MAX, 0, 1];
    let missing = grid(&[(0, 1, 2, 0), (0, 1, 3, 1)]);
    assert_eq!(gain(&later, 0, 1, &missing), 2);
    assert_eq!(gain(&later, 1, 1, &missing), 0);
}
