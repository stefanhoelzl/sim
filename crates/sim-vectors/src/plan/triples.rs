//! The triples of an operation with two edges: each level of an operation column (a shift's type, a selector, one
//! bit, the carry where every word reads it: ADC's and SBC's, not RRX's alone) with each two values' edges, of MSR with
//! each value and state, and a hint's corners, which pairs alone don't reach (an LSR by 32 of a value with bit 31 set). The design's rows show many; a row of its own, named `e`, shows each other one that can be.

use std::collections::BTreeSet;

use super::{Column, EDGES, Plan, Row};
use crate::cases::Position;
use crate::rules;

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
        let operation = |letter: char| {
            let field = self.fields.iter().find(|f| f.letter == letter);
            field.is_some_and(super::typed::Field::is_operation)
        };
        (0..self.columns.len())
            .filter(|&c| match self.columns[c] {
                Column::Field(letter) => operation(letter),
                Column::Carry => self.summary.words.carry,
                _ => false,
            })
            .collect()
    }

    /// The value columns, of a plan that has triples: none of a store, whose values are written, not operated on.
    fn value_columns(&self) -> Vec<usize> {
        if self.summary.access.store {
            return Vec::new();
        }
        (0..self.columns.len())
            .filter(|&c| matches!(self.columns[c], Column::Value(_)))
            .collect()
    }

    /// The triples claimed: every operation level with every two value columns' edges, and every level of the value MSR
    /// writes with every level of the state its special register's write reads.
    pub(crate) fn wanted(&self) -> BTreeSet<Triple> {
        let values = two(&self.value_columns());
        let mut out = BTreeSet::new();
        for (op, level, value, state) in self.state_triples() {
            let all =
                (0..self.counts[value]).flat_map(|x| (0..self.counts[state]).map(move |y| (x, y)));
            out.extend(all.map(|(x, y)| (op, level, value, x, state, y)));
        }
        out.extend(self.corners());
        for op in self.operations() {
            for &(first, second) in &values {
                let edges = (0..self.counts[op]).flat_map(edges);
                out.extend(edges.map(|(level, x, y)| (op, level, first, x, second, y)));
            }
        }
        out
    }

    /// The hint's corners as triples: each operand's column with its value's level.
    pub(super) fn corners(&self) -> Vec<Triple> {
        let at = |&(letter, value): &(char, u32)| {
            let column = Column::Value(letter);
            let c = self.columns.iter().position(|&x| x == column);
            let values = self.listed(letter);
            c.zip(values.iter().position(|v| v.value == value))
        };
        let corners = self.hint.corners.iter();
        corners
            .filter_map(|corner| {
                let places: Vec<(usize, usize)> = corner.iter().filter_map(at).collect();
                let three = places.first_chunk::<3>();
                three.map(|[x, y, z]| (x.0, x.1, y.0, y.1, z.0, z.1))
            })
            .collect()
    }

    /// Of a special register field and the value written of the hint's writes ([`super::hints::Writes`], MSR's), each
    /// special register with the value and the column of the state whose value the write's effect depends on.
    pub(super) fn state_triples(&self) -> Vec<(usize, usize, usize, usize)> {
        let at = |c: Column| self.columns.iter().position(|&x| x == c);
        let Some(writes) = self.hint.writes else {
            return Vec::new();
        };
        let columns = (Column::Field(writes.register), Column::Value(writes.value));
        let Some((sysm, value)) = at(columns.0).zip(at(columns.1)) else {
            return Vec::new();
        };
        let state = |class: rules::Class| match class {
            rules::Class::Pattern(v, _) => {
                let states = writes.states.iter();
                let found = states.into_iter().find(|(values, _)| values.contains(&v));
                found.and_then(|&(_, column)| at(column))
            }
            _ => None,
        };
        let registers = self.column_classes(sysm).into_iter().enumerate();
        registers
            .filter_map(|(level, class)| Some((sysm, level, value, state(class)?)))
            .collect()
    }

    /// The triples `row` shows: of its operation levels and its values held; those of an irregular value are none of
    /// [`Plan::wanted`].
    pub(crate) fn triples_of(&self, row: &Row) -> Vec<Triple> {
        let Some(insn) = self.word(row) else {
            return Vec::new();
        };
        let levels = &row.levels;
        let f = self.rule.fields_of(insn.word());
        if self.without_effect(levels, f).is_some() {
            return Vec::new();
        }
        let held = self.held(levels, insn);
        let values: Vec<usize> = self
            .value_columns()
            .into_iter()
            .filter(|&c| held[c])
            .collect();
        let values = two(&values);
        let ops = self.operations();
        let at = |c: usize| levels[c];
        let state = self.state_triples().into_iter();
        let of_state = state
            .filter(|&(op, level, value, _)| at(op) == level && held[value])
            .map(|(op, level, value, state)| (op, level, value, at(value), state, at(state)));
        let holds = |c: usize, l: usize| levels[c] == l && held[c];
        let of_corners = self
            .corners()
            .into_iter()
            .filter(|t| holds(t.0, t.1) && holds(t.2, t.3) && holds(t.4, t.5));
        ops.iter()
            .flat_map(|&op| {
                values
                    .iter()
                    .map(move |&(a, b)| (op, at(op), a, at(a), b, at(b)))
            })
            .chain(of_state)
            .chain(of_corners)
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
            let number = 2 * rows.len() + out.len();
            let Some(row) = self.triple_row(t, number) else {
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

    /// The row `number` of the triple `t`: of the first combination, from the row's number on, whose row with the
    /// triple's levels shows it.
    fn triple_row(&self, triple: Triple, number: usize) -> Option<Row> {
        let (op, level, a, x, b, y) = triple;
        let name = format!(
            "e{},{},{}",
            self.level_name(op, level),
            self.level_name(a, x),
            self.level_name(b, y)
        );
        let mut pins = vec![None; self.counts.len()];
        (pins[op], pins[a], pins[b]) = (Some(level), Some(x), Some(y));
        let shows = |row: &Row| self.triples_of(row).contains(&triple);
        self.chosen_row((&name, number), &pins, Position::Outside, shows)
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
