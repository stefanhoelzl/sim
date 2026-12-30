//! The third step: the expected outcomes of a class, from its inputs and the board's results alone.
//!
//! Every input has an expected outcome: its masked run's, with the case's own PRIMASK and FAULTMASK, where that run
//! completed; else its run's with both 0. An input without a current result (none of its id, or one of another line's
//! hash) fails the step with its id.
//!
//! The plan of each encoding is built again, so that the inputs are its rows and the pairs and triples the expected
//! outcomes show are counted, with those no row can show, and the limit column's levels no row holds named.

use std::collections::{BTreeMap, BTreeSet};

use crate::cases::Class;
use crate::format::{Expected, ExpectedFile, Input, InputFile, Outcome, Recorded, ResultFile};
use crate::inputs::Rows;
use crate::items::{Pair, pairs};
use crate::plan::{Plan, Row, Triple};

/// How many of the claimed pairs or triples the expected outcomes show, and how many are left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    /// Those an expected outcome shows.
    pub(crate) shown: usize,
    /// Those none shows.
    pub(crate) left: usize,
    /// All.
    pub(crate) of: usize,
}

/// What `expect` gives for a class.
#[derive(Debug)]
pub(crate) struct Expectation {
    /// The expected file.
    pub(crate) expected: ExpectedFile,
    /// Per encoding, the pairs and triples no row can show, by reason.
    pub(crate) never: Vec<String>,
    /// The pairs of every two columns.
    pub(crate) pairs: Count,
    /// The triples of an operation with two edges.
    pub(crate) triples: Count,
}

/// The expected outcomes of `class` from `inputs` and the board's `results`.
///
/// # Errors
/// Inputs that aren't the plan's rows, results of another class, or inputs without a current result, named.
pub(crate) fn expect(
    class: Class,
    inputs: &InputFile,
    results: &ResultFile,
) -> Result<Expectation, String> {
    if results.class != inputs.class {
        return Err(format!(
            "the results of {} aren't those of the inputs of {}",
            results.class, inputs.class
        ));
    }
    let by: BTreeMap<&str, &Recorded> =
        results.results.iter().map(|r| (r.id.as_str(), r)).collect();
    // Each input's result, once, in the inputs' order.
    let mut missing = Vec::new();
    let resolved: Vec<&Recorded> = inputs
        .inputs
        .iter()
        .filter_map(|i| {
            let r = by.get(i.id().as_str()).copied();
            if r.is_none() {
                missing.push(i.id());
            }
            r
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "{} inputs without a result: {}",
            missing.len(),
            missing.join(", ")
        ));
    }
    let mut run = Run::new(inputs, &resolved);
    for e in 0..class.encodings().len() {
        match class {
            Class::Described(i) => run.encoding(&Plan::new((i, e)))?,
            Class::Undefined | Class::UndefinedFp => run.undefined(class.encodings()[e]),
        }
    }
    if let Some(input) = inputs.inputs.get(run.at) {
        return Err(format!("{}: no row of the plan", input.id()));
    }
    Ok(run.out)
}

/// The expected line of `input` from its result `r`: the masked run's outcome where it completed, else the plain one.
fn expected(input: &Input, r: &Recorded) -> Expected {
    let (masks, outcome) = match &r.masked {
        Some(m @ Outcome::Final(_)) => (input.masks(), m.clone()),
        _ => ((0, 0), r.plain.clone()),
    };
    Expected {
        id: input.id(),
        masks,
        outcome,
    }
}

/// A merge in progress.
struct Run<'a> {
    inputs: &'a InputFile,
    /// Each input's result, in the inputs' order.
    results: &'a [&'a Recorded],
    /// The next input.
    at: usize,
    out: Expectation,
}

impl<'a> Run<'a> {
    /// The merge of `inputs` and `results`, nothing decided yet.
    fn new(inputs: &'a InputFile, results: &'a [&'a Recorded]) -> Self {
        Self {
            inputs,
            results,
            at: 0,
            out: Expectation {
                expected: ExpectedFile {
                    class: inputs.class.clone(),
                    lines: Vec::new(),
                },
                never: Vec::new(),
                pairs: Count::default(),
                triples: Count::default(),
            },
        }
    }

    /// The next input, which must be `id`'s.
    fn next(&mut self, id: &str) -> Result<usize, String> {
        let at = self.at;
        match self.inputs.inputs.get(at) {
            Some(input) if input.id() == id => {
                self.at += 1;
                Ok(at)
            }
            Some(input) => Err(format!("{}: not the plan's row {id}", input.id())),
            None => Err(format!("no input of the plan's row {id}")),
        }
    }

    /// The rows of `plan`, each with its expected line, then its pairs and triples counted.
    fn encoding(&mut self, plan: &Plan) -> Result<(), String> {
        let rows = Rows::of(plan);
        let encoding = plan.names().1;
        let mut vectors: Vec<&Row> = Vec::new();
        for row in rows.all().filter(|row| plan.word(row).is_some()) {
            let at = self.next(&format!("{encoding} {}", row.name))?;
            self.decide(at);
            vectors.push(row);
        }
        // The pairs the design's rows show, one that doesn't stand none.
        let design = rows.design.rows.iter();
        let shown: BTreeSet<Pair> = design
            .flat_map(|row| plan.shows(row).unwrap_or_default())
            .collect();
        self.count(plan, &rows, &shown, &vectors);
        for (row, _) in &rows.limits.rows {
            let at = self.next(&format!("{encoding} {}", row.name))?;
            self.decide(at);
        }
        for (row, _) in Rows::unpredictable(plan) {
            let at = self.next(&format!("{encoding} {}", row.name))?;
            self.decide(at);
        }
        Ok(())
    }

    /// Counts the pairs and the triples of `plan` that the rows show, and names those no row can show.
    fn count(&mut self, plan: &Plan, rows: &Rows, shown: &BTreeSet<Pair>, vectors: &[&Row]) {
        let counts = plan.counts();
        let all = if counts.len() < 2 {
            counts.first().copied().unwrap_or(0)
        } else {
            pairs(counts).count()
        };
        self.out.pairs.of += all;
        self.out.pairs.shown += shown.len();
        self.out.pairs.left += all - shown.len();
        let wanted = plan.wanted();
        let by_vectors: BTreeSet<Triple> = vectors
            .iter()
            .flat_map(|row| plan.triples_of(row))
            .filter(|t| wanted.contains(t))
            .collect();
        self.out.triples.of += wanted.len();
        self.out.triples.shown += by_vectors.len();
        self.out.triples.left += wanted.len() - by_vectors.len();
        let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, why) in &rows.design.left {
            *reasons.entry(why).or_default() += 1;
        }
        let mut lines: Vec<String> = reasons
            .iter()
            .map(|(why, n)| format!("{n} pairs: {why}"))
            .collect();
        if let Some((_, why)) = rows.triples.left.first() {
            lines.push(format!("{} triples: {why}", rows.triples.left.len()));
        }
        let mut limits: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, why) in &rows.limits.left {
            *limits.entry(why).or_default() += 1;
        }
        lines.extend(
            limits
                .iter()
                .map(|(why, n)| format!("{n} limit levels: {why}")),
        );
        if !lines.is_empty() {
            self.out
                .never
                .push(format!("{}: {}", plan.names().1, lines.join(", ")));
        }
    }

    /// The undefined words of the encoding `encoding`: every input of it, in order.
    fn undefined(&mut self, encoding: &str) {
        let of = |i: &Input| i.encoding == encoding;
        while self.inputs.inputs.get(self.at).is_some_and(of) {
            let at = self.at;
            self.at += 1;
            self.decide(at);
        }
    }

    /// Adds the expected line of the input `at` from its result.
    fn decide(&mut self, at: usize) {
        let line = expected(&self.inputs.inputs[at], self.results[at]);
        self.out.expected.lines.push(line);
    }
}

#[cfg(test)]
mod tests;
