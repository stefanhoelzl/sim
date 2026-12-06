//! The covering of the firmware's systematic cases, shared by the unit tests of fw-core and fw-protocol through
//! `#[path]`: a covering of every pair of values of every pair of columns, and a hash of a row's identity for the
//! values the covering leaves open.

use std::vec::Vec;

/// Rows over columns of `levels` values each, in which every pair of values of every pair of columns meets.
///
/// The rows are the orthogonal array of strength 2 over the prime `q`, the smallest one at least the most values of a
/// column and the number of columns: row (x, y) holds (x + c * y) mod q in column c, so any two columns hold each pair
/// of values in exactly one row, as the difference of two column numbers is invertible mod q. A column of n values
/// takes each value mod n, which keeps every pair. q * q rows.
pub(crate) fn pairs(levels: &[usize]) -> Vec<Vec<usize>> {
    let widest = levels.iter().copied().fold(levels.len(), usize::max);
    // Bertrand: a prime lies between n and 2n.
    let q = (widest.max(2)..=2 * widest.max(2))
        .find(|&p| (2..p).all(|d| p % d != 0))
        .expect("a prime lies between n and 2n");
    let row = |(x, y): (usize, usize)| {
        levels
            .iter()
            .enumerate()
            .map(|(c, &n)| (x + c * y) % q % n)
            .collect()
    };
    (0..q)
        .flat_map(|x| (0..q).map(move |y| (x, y)))
        .map(row)
        .collect()
}

/// A hash of a row's `identity` (its rule, its row number, its column, and so on): splitmix64's finalizer, folded over
/// the parts.
pub(crate) fn hash(identity: &[u64]) -> u64 {
    identity.iter().fold(0x5EED, |h, &part| {
        let mut z = (h ^ part).wrapping_add(0x9E37_79B9_7F4A_7C15);
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    })
}

#[test]
fn every_pair_of_values_of_every_pair_of_columns_meets_in_a_row() {
    let levels = [3, 1, 5, 2];
    let rows = pairs(&levels);
    assert_eq!(rows.len(), 25, "q = 5");
    for (a, &na) in levels.iter().enumerate() {
        for (b, &nb) in levels.iter().enumerate().skip(a + 1) {
            for (va, vb) in (0..na).flat_map(|va| (0..nb).map(move |vb| (va, vb))) {
                assert!(
                    rows.iter().any(|r| r[a] == va && r[b] == vb),
                    "columns {a} {b}: {va} {vb}"
                );
            }
        }
    }
    assert!(
        rows.iter()
            .all(|r| r.iter().zip(levels).all(|(&v, n)| v < n))
    );
}

#[test]
fn the_hash_depends_on_every_part_and_its_order() {
    assert_ne!(hash(&[1, 2]), hash(&[2, 1]));
    assert_ne!(hash(&[1, 2]), hash(&[1, 3]));
    assert_eq!(hash(&[7, 8]), hash(&[7, 8]));
}
