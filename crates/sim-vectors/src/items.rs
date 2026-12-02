//! The pairs of levels of two columns, which an encoding's rows cover, and the classes of a word's fields: the
//! inverse of the plan's values, the guard that a row's word has the row's levels.

use crate::rules::{Field, Fields, Kind};

/// A pair of levels of two columns: the first column and its level, the second and its.
pub(crate) type Pair = (usize, usize, usize, usize);

/// Every pair of levels of two columns with `counts` levels.
pub(crate) fn pairs(counts: &[usize]) -> impl Iterator<Item = Pair> {
    let columns = || counts.iter().copied().enumerate();
    columns()
        .flat_map(move |(c1, n1)| columns().skip(c1 + 1).map(move |(c2, n2)| (c1, n1, c2, n2)))
        .flat_map(|(c1, n1, c2, n2)| {
            (0..n1).flat_map(move |l1| (0..n2).map(move |l2| (c1, l1, c2, l2)))
        })
}

/// The class of each of `fields` in the word of `f`, `None` for a value in no class, which the plan never makes.
pub(crate) fn classify_fields(
    fields: &[Field],
    f: Fields,
) -> impl Iterator<Item = Option<usize>> + '_ {
    fields.iter().map(move |&(letter, kind, bits)| {
        let amount = match kind {
            Kind::Shift(amount) => f.get(amount),
            _ => 0,
        };
        class_of(kind, bits.len(), f.get(letter), amount)
    })
}

/// The class of the value `v` of a field of `kind` and `width` bits, a shift's with its `amount`.
fn class_of(kind: Kind, width: usize, v: u32, amount: u32) -> Option<usize> {
    let ones = (1 << width) - 1;
    let n = v as usize;
    Some(match kind {
        Kind::Reg => n,
        Kind::Amount => 0,
        Kind::Cond => return (n < kind.classes(width)).then_some(n),
        Kind::Shift(_) => 2 * n + usize::from(amount != 0),
        // The top five bits: a rotation, from 8, or the form of a byte, not 0, in the low eight.
        Kind::ModImm if v >> 7 >= 8 => 4,
        Kind::ModImm => return (v & 0xFF != 0).then_some(n >> 8),
        Kind::Imm if v == 0 => 0,
        Kind::List if v.is_power_of_two() => 0,
        Kind::Imm | Kind::List if v == ones => 1,
        Kind::Imm | Kind::List => 2,
        Kind::Values(values) => return values.iter().position(|&value| value == v),
        Kind::Mask => return (v != 0).then(|| 3 - v.trailing_zeros() as usize),
    })
}

#[cfg(test)]
mod tests;
