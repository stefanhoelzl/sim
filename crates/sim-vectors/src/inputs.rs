//! The first step: a class's inputs from its plan alone, no oracle.
//!
//! Each encoding's rows ([`crate::plan`]): the design's, the triples', and the others', each the case of its row where its
//! word stands; the undefined words ([`undefined`]), one in 8 last in an IT block of AL. An input's PRIMASK and
//! FAULTMASK are the case's own, which an oracle sets only where the case completes with both 0.

use crate::cases::{Class, undefined};
use crate::format::{Input, InputFile, Memory, Pattern};
use crate::plan::{Design, Plan, Prepared, Row, Triples, masks, preserved_state};
use crate::rules::Rule;

/// The rules of `class`, one for each of its encodings; none for the undefined words.
pub(crate) fn rules_of(class: Class) -> Vec<Option<Rule>> {
    (0..class.encodings().len())
        .map(|e| class.rule(e).copied())
        .collect()
}

/// An encoding's rows, in the order of its inputs: the design's, the triples', then the others.
pub(crate) struct Rows {
    /// The design: its rows, and the pairs no row can show.
    pub(crate) design: Design,
    /// The triples' rows, and those no row can show.
    pub(crate) triples: Triples,
    /// The rows in IT blocks, of an unaligned base, and of a condition.
    pub(crate) others: Vec<Row>,
}

impl Rows {
    /// The rows of `plan`.
    pub(crate) fn of(plan: &Plan<'_>) -> Self {
        let design = plan.design();
        let triples = plan.triples(&design.rows);
        Self {
            design,
            triples,
            others: plan.others(),
        }
    }

    /// Every row, in the order of the inputs.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Row> {
        let rows = self.design.rows.iter().chain(&self.triples.rows);
        rows.chain(&self.others)
    }
}

/// The inputs of `class`.
pub(crate) fn inputs(class: Class) -> InputFile {
    inputs_rules(class, &rules_of(class))
}

/// The inputs of `class` with `rules`, one for each of its encodings (none for the undefined words).
pub(crate) fn inputs_rules(class: Class, rules: &[Option<Rule>]) -> InputFile {
    let mut inputs = Vec::new();
    for (e, rule) in rules.iter().enumerate() {
        match rule {
            Some(rule) => {
                let plan = Plan::new(class, e, rule);
                let rows = Rows::of(&plan);
                let cases = rows
                    .all()
                    .filter_map(|row| plan.case(row).map(|p| input(p, &row.name)));
                inputs.extend(cases);
            }
            None => inputs.extend(undefined_inputs(class, e)),
        }
    }
    InputFile {
        class: class.name().into(),
        inputs,
    }
}

/// The input of `p`, the case of the row `name`: its masks its own, its memory its pattern.
fn input(p: Prepared, name: &str) -> Input {
    let case = p.case;
    Input {
        encoding: case.encoding.into(),
        row: name.into(),
        insn: case.insn,
        state: case.state.with_masks(p.masks),
        pattern: Pattern {
            memory: p.memory,
            sp: p.loads_sp,
        },
    }
}

/// The undefined words of the encoding `e` (`T16`, `T32`) of `class`, a covering ([`undefined`]), in the states of their
/// numbers, one in 8 last in an IT block of AL, the others outside one, so that no condition skips them; their memory
/// the bytes no store writes.
fn undefined_inputs(class: Class, e: usize) -> Vec<Input> {
    let encoding = class.encodings()[e];
    let words = undefined(e == 1).into_iter().enumerate();
    words
        .map(|(i, insn)| {
            let mut state = preserved_state(i);
            // ITSTATE 0xE8, AL and the last of its block: IT[7:2] at bits 15:10.
            state.xpsr |= if i % 8 == 7 { 0x3A << 10 } else { 0 };
            Input {
                encoding: encoding.into(),
                row: format!("{i:02x}"),
                insn,
                state: state.with_masks(masks(i)),
                pattern: Pattern {
                    memory: Memory::Store,
                    sp: false,
                },
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
