//! The triples of an operation with two edges: each level of an operation column (a shift's type, a selector, one
//! bit, the carry of ADC and SBC) with each two values' edges, which pairs alone don't reach (an LSR by 32 of a value
//! with bit 31 set). The design's rows show many; a row of its own, named `e`, shows each other one that can be.

use std::collections::BTreeSet;

use super::{Column, EDGES, Plan, Row, TRIES, count, outside};
use crate::rng::{Rng, hash};
use crate::rules::Kind;

/// A triple: the operation column and its level, then two value columns, each with an edge.
pub(crate) type Triple = (usize, usize, usize, usize, usize, usize);

/// The rows of the triples no other row shows, and the triples no row can show, with the reason.
#[derive(Debug)]
pub(crate) struct Triples {
    /// The rows, named `e` and the triple's levels.
    pub(crate) rows: Vec<Row>,
    /// The triples no standing word shows.
    pub(crate) left: Vec<(Triple, &'static str)>,
}

impl Plan<'_> {
    /// The columns that choose the operation.
    pub(super) fn operations(&self) -> Vec<usize> {
        let carry = ["ADC", "SBC"]
            .iter()
            .any(|i| self.rule.instruction.starts_with(i));
        let kind = |letter: char| {
            self.fields
                .iter()
                .find(|f| f.0 == letter)
                .map(|f| (f.1, f.2.len()))
        };
        (0..self.columns.len())
            .filter(|&c| match self.columns[c] {
                Column::Field(letter) => matches!(
                    kind(letter),
                    Some((Kind::Shift(_) | Kind::Values(_), _) | (Kind::Imm, 1))
                ),
                Column::Carry => carry,
                _ => false,
            })
            .collect()
    }

    /// The value columns, of a plan that has triples: none of a store, whose values are written, not operated on.
    fn value_columns(&self) -> Vec<usize> {
        if self.rule.instruction.starts_with("ST") {
            return Vec::new();
        }
        (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Value(_)))
            .collect()
    }

    /// The triples claimed: every operation level with every two value columns' edges.
    pub(crate) fn wanted(&self) -> BTreeSet<Triple> {
        let values = two(&self.value_columns());
        let mut out = BTreeSet::new();
        for op in self.operations() {
            for &(first, second) in &values {
                let edges = (0..self.counts[op]).flat_map(edges);
                out.extend(edges.map(|(level, x, y)| (op, level, first, x, second, y)));
            }
        }
        out
    }

    /// The triples `row` shows: of its operation levels and its values held; those of an irregular value are none of
    /// [`Plan::wanted`].
    pub(crate) fn triples_of(&self, row: &Row) -> Vec<Triple> {
        let Some(insn) = self.word(row) else {
            return Vec::new();
        };
        let held = self.held(&row.levels, insn);
        let levels = &row.levels;
        let values: Vec<usize> = self
            .value_columns()
            .into_iter()
            .filter(|&c| held[c])
            .collect();
        let values = two(&values);
        let ops = self.operations();
        let at = |c: usize| levels[c];
        ops.iter()
            .flat_map(|&op| {
                values
                    .iter()
                    .map(move |&(a, b)| (op, at(op), a, at(a), b, at(b)))
            })
            .collect()
    }

    /// A row for each triple of [`Plan::wanted`] that none of `rows` shows nor an earlier row of these.
    pub(crate) fn triples(&self, rows: &[Row]) -> Triples {
        let mut left = self.wanted();
        for shown in rows.iter().flat_map(|row| self.triples_of(row)) {
            left.remove(&shown);
        }
        let (mut out, mut none) = (Vec::new(), Vec::new());
        while let Some(t) = left.pop_first() {
            let Some(row) = self.triple_row(t) else {
                none.push((t, "no word holds both values"));
                continue;
            };
            for shown in self.triples_of(&row) {
                left.remove(&shown);
            }
            out.push(row);
        }
        Triples {
            rows: out,
            left: none,
        }
    }

    /// The row of the triple `t`: its other levels from its name's hash, else the first standing word that shows it.
    fn triple_row(&self, triple: Triple) -> Option<Row> {
        let (op, level, a, x, b, y) = triple;
        let name = format!(
            "e{},{},{}",
            self.level_name(op, level),
            self.level_name(a, x),
            self.level_name(b, y)
        );
        let mut rng = Rng::new(hash(&format!("{} {name}", self.key())));
        let fix = |mut levels: Vec<usize>| {
            (levels[op], levels[a], levels[b]) = (level, x, y);
            levels
        };
        let mut random = (0..TRIES).map(|_| {
            fix(self
                .counts
                .iter()
                .map(|&n| rng.below(count(n)) as usize)
                .collect())
        });
        let shows = |levels: &Vec<usize>| {
            let row = outside(name.clone(), levels.clone());
            self.triples_of(&row).contains(&triple)
        };
        let base = fix(vec![0; self.counts.len()]);
        let kept = [op];
        let levels = random
            .find(|other| shows(other))
            .or_else(|| self.standing_with(&base, &kept, shows));
        levels.map(|levels| outside(name.clone(), levels))
    }
}

/// Every two of `columns`, the first before the second.
fn two(columns: &[usize]) -> Vec<(usize, usize)> {
    let pairs = columns.iter().enumerate();
    pairs
        .flat_map(|(i, &a)| columns[i + 1..].iter().map(move |&b| (a, b)))
        .collect()
}

/// The triples' levels of the operation level `l`: it with each two edges.
fn edges(l: usize) -> impl Iterator<Item = (usize, usize, usize)> {
    (0..EDGES.len()).flat_map(move |x| (0..EDGES.len()).map(move |y| (l, x, y)))
}
