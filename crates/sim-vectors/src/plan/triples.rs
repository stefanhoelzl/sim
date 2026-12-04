//! The triples of an operation with two edges: each level of an operation column (a shift's type, a selector, one
//! bit, the carry of ADC and SBC) with each two values' edges, of MSR with each value and state, and a rule's corners, which pairs alone don't reach (an LSR by 32 of a value
//! with bit 31 set). The design's rows show many; a row of its own, named `e`, shows each other one that can be.

use std::collections::BTreeSet;

use super::values::levels;
use super::{Column, EDGES, Plan, Row, listed, outside};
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

    /// The rule's corners as triples: each operand's column with its value's level.
    fn corners(&self) -> Vec<Triple> {
        let at = |&(letter, value): &(char, u32)| {
            let column = Column::Value(letter);
            let c = self.columns.iter().position(|&x| x == column);
            let values = listed(self.rule, letter);
            c.zip(values.iter().position(|v| v.value == value))
        };
        let corners = self.rule.corners.iter();
        corners
            .filter_map(|corner| {
                let places: Vec<(usize, usize)> = corner.iter().filter_map(at).collect();
                let three = places.first_chunk::<3>();
                three.map(|[x, y, z]| (x.0, x.1, y.0, y.1, z.0, z.1))
            })
            .collect()
    }

    /// Of MSR, its `SYSm` with each special register, the value, and the column of the state whose value the write's effect
    /// depends on [DDI0553 rB.z §C2.4.126]: SPSEL for MSP, PSP, and CONTROL, BASEPRI for BASEPRI and `BASEPRI_MAX`, the
    /// masks for PRIMASK and FAULTMASK.
    fn state_triples(&self) -> Vec<(usize, usize, usize, usize)> {
        let at = |c: Column| self.columns.iter().position(|&x| x == c);
        let Some((sysm, value)) = at(Column::Field('x')).zip(at(Column::Value('n'))) else {
            return Vec::new();
        };
        let registers = self.fields.iter().filter(|f| f.0 == 'x');
        let registers = registers.flat_map(|f| levels(f.1, f.2.len()));
        let state = |register: u32| match register {
            8 | 9 | 20 => at(Column::Spsel),
            17 | 18 => at(Column::Basepri),
            16 | 19 => at(Column::Masks),
            _ => None,
        };
        registers
            .enumerate()
            .filter_map(|(level, (r, _))| Some((sysm, level, value, state(r)?)))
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
            let number = 2 * self.base.len() + out.len();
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

    /// The row `number` of the triple `t`: the first of the design's rows, from the row's number on, that shows it once its
    /// levels are set, else the first standing word that does.
    fn triple_row(&self, triple: Triple, number: usize) -> Option<Row> {
        let (op, level, a, x, b, y) = triple;
        let name = format!(
            "e{},{},{}",
            self.level_name(op, level),
            self.level_name(a, x),
            self.level_name(b, y)
        );
        let fix = |mut levels: Vec<usize>| {
            (levels[op], levels[a], levels[b]) = (level, x, y);
            levels
        };
        let rows = self.base.len();
        let mut designs = (0..rows).map(|k| fix(self.base[(number + k) % rows].clone()));
        let shows = |levels: &Vec<usize>| {
            let row = outside(name.clone(), number, levels.clone());
            self.triples_of(&row).contains(&triple)
        };
        let base = fix(vec![0; self.counts.len()]);
        let kept = [op];
        let levels = designs
            .find(|other| shows(other))
            .or_else(|| self.standing_with(&base, &kept, 0, shows));
        levels.map(|levels| outside(name.clone(), number, levels))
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
