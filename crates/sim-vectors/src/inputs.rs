//! The first step: a class's inputs from its plan alone, no oracle.
//!
//! Each encoding's rows ([`crate::plan`]): the design's, the triples', and the others', each the case of its row where its
//! word stands, then the limit column's, each with its case; the undefined words ([`undefined`]), one in 8 last in an IT block of AL. An input's PRIMASK and
//! FAULTMASK are the case's own, which an oracle sets only where the case completes with both 0.

use crate::cases::{Class, undefined, undefined_fp};
use crate::format::{Fp, Input, InputFile, Memory, Pattern};
use crate::plan::{
    Design, Forbidden, Limits, Plan, Prepared, Row, Triples, masks, preserved_state,
    undefined_state,
};

/// An encoding's rows, in the order of its inputs: the design's, the triples', the others, then the limit column's.
pub(crate) struct Rows {
    /// The design: its rows, and the pairs no row can show.
    pub(crate) design: Design,
    /// The triples' rows, and those no row can show.
    pub(crate) triples: Triples,
    /// The rows in IT blocks, of an unaligned base, and of a condition.
    pub(crate) others: Vec<Row>,
    /// The limit column's rows, each with its case, and the levels none holds.
    pub(crate) limits: Limits,
}

impl Rows {
    /// The rows of `plan`.
    pub(crate) fn of(plan: &Plan) -> Self {
        let design = plan.design();
        let triples = plan.triples(&design.rows);
        let limits = plan.limits(&design.rows);
        Self {
            design,
            triples,
            others: plan.others(),
            limits,
        }
    }

    /// Every row but the limit column's, in the order of the inputs.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Row> {
        let rows = self.design.rows.iter().chain(&self.triples.rows);
        rows.chain(&self.others)
    }

    /// The rows past `plan`'s, each with its case, in the order of their inputs after its others
    /// (specs/architecture/isa-vectors.md, "The rows of UNPREDICTABLE words"): those of the plan of its encoding's
    /// UNPREDICTABLE words ([`Forbidden::of`], [`Plan::forbidden_rows`]), its should-be fields at their other values ([`Plan::should_be_rows`]), whose case no
    /// verdict decides, and its store-exclusives at an address their size doesn't divide with the monitor set there
    /// ([`Plan::exclusive_rows`]); and the fixed words of the hint of an encoding of the FPU ([`Plan::fixed_rows`]).
    pub(crate) fn unpredictable(plan: &Plan) -> Vec<(Row, Prepared)> {
        let forbidden = Forbidden::of(plan);
        let rows = forbidden.forbidden_rows(0).into_iter();
        let mut out: Vec<(Row, Prepared)> = rows
            .filter_map(|row| forbidden.case(&row).map(|p| (row, p)))
            .collect();
        let should_be = plan.should_be_rows(out.len()).into_iter();
        out.extend(should_be.map(|row| {
            let p = plan.prepare(&row);
            (row, p)
        }));
        let exclusive = plan.exclusive_rows(out.len()).into_iter();
        out.extend(exclusive.filter_map(|row| plan.exclusive_case(&row).map(|p| (row, p))));
        out.extend(plan.fixed_rows(out.len()));
        out
    }
}

/// The inputs of `class`: its encodings' in their order.
pub(crate) fn inputs(class: Class) -> InputFile {
    let inputs = (0..class.encodings().len()).flat_map(|e| encoding_inputs(class, e));
    InputFile {
        class: class.name().into(),
        inputs: inputs.collect(),
    }
}

/// The inputs of the encoding `e` of `class`: of a described one the cases of its rows, then those of its limit column's
/// rows, then those of the rows past its plan.
pub(crate) fn encoding_inputs(class: Class, e: usize) -> Vec<Input> {
    match class {
        Class::Described(i) => {
            let plan = Plan::new((i, e));
            let rows = Rows::of(&plan);
            let mut inputs: Vec<Input> = rows
                .all()
                .filter_map(|row| plan.case(row).map(|p| input(p, &row.name)))
                .collect();
            let limited = rows.limits.rows.into_iter();
            inputs.extend(limited.map(|(row, p)| input(p, &row.name)));
            let past = Rows::unpredictable(&plan).into_iter();
            inputs.extend(past.map(|(row, p)| input(p, &row.name)));
            inputs
        }
        Class::Undefined => {
            let words = undefined(e == 1).into_iter();
            undefined_inputs(class, e, words.map(|w| (w, None)))
        }
        Class::UndefinedFp => {
            let words = undefined_fp(e == 0).into_iter();
            let each = words.flat_map(|w| [false, true].map(|on| (w, on)));
            let each = each.enumerate();
            undefined_inputs(
                class,
                e,
                each.map(|(i, (w, on))| (w, Some(undefined_state(i, on)))),
            )
        }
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

/// The undefined words `words` of the encoding `e` of `class`, a covering ([`undefined`], [`undefined_fp`]), each with its
/// FP state, if any, in the states of their numbers, one in 8 last in an IT block of AL, the others outside one, so that
/// no condition skips them; their memory the bytes no store writes.
fn undefined_inputs(
    class: Class,
    e: usize,
    words: impl Iterator<Item = (crate::format::Insn, Option<Fp>)>,
) -> Vec<Input> {
    let encoding = class.encodings()[e];
    words
        .enumerate()
        .map(|(i, (insn, fp))| {
            let mut state = preserved_state(i);
            state.fp = fp;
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

// The FP classes.
#[cfg(test)]
mod fp_tests;
#[cfg(test)]
mod tests;
