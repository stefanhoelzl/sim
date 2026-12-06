//! The third step: the expected outcomes and the disagreements of a class, from its inputs and its oracles' results.
//!
//! Each case is decided on its outcomes with PRIMASK and FAULTMASK 0, in this order: an access outside its regions
//! (an oracle's trace) is `platform`; a load of the pc from an address that isn't a multiple of 4 (the trace) or an
//! outcome with bits 1:0 of SP set is `unpredictable` [DDI0553 rB.z §C2.4.78 p.670, §C1.4.4 p.469 RDSDB]; where the
//! oracles disagree and one gives the outcome a rule of DDI0553 sets ([`crate::rules::Ruling`]), that outcome, ruled,
//! and a disagreement; a bus, memory-management, or secure fault the oracles agree on is `platform` (the oracles'
//! memory map, not the instruction); an outcome they agree on is expected unless it isn't DDI0553's (`unexpected`,
//! listed); else `disagree`. Where both completed and agree, the outcome with the case's masks is the expected one,
//! with those masks, if the oracles agree on it too; else the one with 0.
//!
//! The plan of each encoding is built again, so that the inputs are its rows and the pairs and triples the expected
//! outcomes show are counted, with those left and those no row can show.

use std::collections::{BTreeMap, BTreeSet};

use crate::cases::{Class, undefined_outcome};
use crate::format::{
    DisagreementFile, Exception, Expected, ExpectedFile, ExpectedLine, ExpectedOutcome, Input,
    InputFile, Outcome, Reason, Recorded, ResultFile, Ruled, State,
};
use crate::inputs::{Rows, rules_of};
use crate::items::{Pair, pairs};
use crate::oracle::{Access, regions};
use crate::plan::{Plan, Row, Triple};
use crate::rules::Rule;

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
    /// The disagreements file.
    pub(crate) disagreements: DisagreementFile,
    /// The disagreeing cases of each encoding, ruled ones included.
    pub(crate) counts: BTreeMap<String, usize>,
    /// The cases whose agreed outcome isn't the one DDI0553 gives, each with both.
    pub(crate) unexpected: Vec<String>,
    /// The pairs no expected outcome shows though a row can: the encoding, the pair, the reasons of its rows.
    pub(crate) left: Vec<String>,
    /// Per encoding, the pairs and triples no row can show, by reason.
    pub(crate) never: Vec<String>,
    /// The pairs of every two columns.
    pub(crate) pairs: Count,
    /// The triples of an operation with two edges.
    pub(crate) triples: Count,
}

impl Expectation {
    /// The number of lines with an outcome, and of those with each reason.
    pub(crate) fn totals(&self) -> (usize, BTreeMap<Reason, usize>) {
        let mut reasons = BTreeMap::new();
        let mut outcomes = 0;
        for line in &self.expected.lines {
            match line.expected {
                Expected::Outcome(_) => outcomes += 1,
                Expected::Skipped(r) => *reasons.entry(r).or_default() += 1,
            }
        }
        (outcomes, reasons)
    }
}

/// The expected outcomes of `class` from `inputs` and the `results` of each oracle.
///
/// # Errors
/// Inputs that aren't the plan's rows, or results that aren't one for each input in their order.
pub(crate) fn expect(
    class: Class,
    inputs: &InputFile,
    results: &[ResultFile],
) -> Result<Expectation, String> {
    expect_rules(class, &rules_of(class), inputs, results)
}

/// [`expect`] with `rules`, one for each encoding of `class` (none for the undefined words).
pub(crate) fn expect_rules(
    class: Class,
    rules: &[Option<Rule>],
    inputs: &InputFile,
    results: &[ResultFile],
) -> Result<Expectation, String> {
    for r in results {
        let ids = r.results.iter().map(|x| x.id.as_str());
        if r.class != inputs.class || !ids.eq(inputs.inputs.iter().map(Input::id)) {
            return Err(format!(
                "the results of {} aren't those of the inputs of {}",
                r.oracle, inputs.class
            ));
        }
    }
    let mut run = Run::new(inputs, results);
    for (e, rule) in rules.iter().enumerate() {
        match rule {
            Some(rule) => run.encoding(&Plan::new(class, e, rule))?,
            None => run.undefined(class.encodings()[e]),
        }
    }
    if let Some(input) = inputs.inputs.get(run.at) {
        return Err(format!("{}: no row of the plan", input.id()));
    }
    Ok(run.out)
}

/// The reasons of the rows of a pair that gave no expected outcome, counted.
type Reasons = BTreeMap<&'static str, usize>;

/// A merge in progress.
struct Run<'a> {
    inputs: &'a InputFile,
    results: &'a [ResultFile],
    /// The next input.
    at: usize,
    out: Expectation,
}

impl<'a> Run<'a> {
    /// The merge of `inputs` and `results`, nothing decided yet.
    fn new(inputs: &'a InputFile, results: &'a [ResultFile]) -> Self {
        let oracles = results.iter().map(|r| r.oracle.clone()).collect();
        Self {
            inputs,
            results,
            at: 0,
            out: Expectation {
                expected: ExpectedFile {
                    class: inputs.class.clone(),
                    oracles,
                    lines: Vec::new(),
                },
                disagreements: DisagreementFile {
                    class: inputs.class.clone(),
                    lines: Vec::new(),
                },
                counts: BTreeMap::new(),
                unexpected: Vec::new(),
                left: Vec::new(),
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

    /// The rows of `plan`, decided, then its pairs and triples counted.
    fn encoding(&mut self, plan: &Plan<'_>) -> Result<(), String> {
        let rows = Rows::of(plan);
        let encoding = plan.rule().encoding;
        let mut shown: BTreeSet<Pair> = BTreeSet::new();
        let mut lost: BTreeMap<Pair, Reasons> = BTreeMap::new();
        let mut vectors: Vec<&Row> = Vec::new();
        let design = rows.design.rows.len();
        let standing = rows
            .all()
            .enumerate()
            .filter(|(_, row)| plan.word(row).is_some());
        for (n, row) in standing {
            let at = self.next(&format!("{encoding} {}", row.name))?;
            let expected = self.decide(Some(plan.rule()), at);
            let pairs = if n < design {
                plan.shows(row).unwrap_or_default()
            } else {
                Vec::new()
            };
            match expected {
                None => {
                    shown.extend(pairs);
                    vectors.push(row);
                }
                Some(reason) => {
                    let reasons = Reasons::from([(reason.name(), 1)]);
                    lost.extend(pairs.into_iter().map(|p| (p, reasons.clone())));
                }
            }
        }
        for (pair, reasons) in lost.into_iter().filter(|(p, _)| !shown.contains(p)) {
            let why: Vec<String> = reasons.iter().map(|(r, n)| format!("{n} {r}")).collect();
            let name = plan.pair_name(pair);
            self.out
                .left
                .push(format!("{encoding} {name}: {}", why.join(", ")));
        }
        self.count(plan, &rows, &shown, &vectors);
        Ok(())
    }

    /// Counts the pairs and the triples of `plan` that the rows with an outcome show, and names those no row can show.
    fn count(&mut self, plan: &Plan<'_>, rows: &Rows, shown: &BTreeSet<Pair>, vectors: &[&Row]) {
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
        if !lines.is_empty() {
            self.out
                .never
                .push(format!("{}: {}", plan.rule().encoding, lines.join(", ")));
        }
    }

    /// The undefined words of the encoding `encoding`: every input of it, in order.
    fn undefined(&mut self, encoding: &str) {
        let of = |i: &Input| i.encoding == encoding;
        while self.inputs.inputs.get(self.at).is_some_and(of) {
            let at = self.at;
            self.at += 1;
            self.decide(None, at);
        }
    }

    /// Decides the input `at` of `rule` (none for an undefined word) and adds its lines: `None` where it has an
    /// outcome, else the reason.
    fn decide(&mut self, rule: Option<&Rule>, at: usize) -> Option<Reason> {
        let input = &self.inputs.inputs[at];
        let recorded: Vec<(&str, &Recorded)> = self
            .results
            .iter()
            .map(|r| (r.oracle.as_str(), &r.results[at]))
            .collect();
        let expected = self.verdict(rule, input, &recorded);
        let disagreeing = match &expected {
            Expected::Outcome(e) => e.ruled.is_some(),
            Expected::Skipped(r) => *r == Reason::Disagree,
        };
        if disagreeing {
            *self.out.counts.entry(input.encoding.clone()).or_default() += 1;
            let outcomes = recorded
                .iter()
                .map(|(name, r)| ((*name).to_owned(), r.plain.clone()));
            self.out
                .disagreements
                .lines
                .push((input.id(), outcomes.collect()));
        }
        let reason = match &expected {
            Expected::Outcome(_) => None,
            Expected::Skipped(r) => Some(*r),
        };
        self.out.expected.lines.push(ExpectedLine {
            id: input.id(),
            expected,
        });
        reason
    }

    /// What `input` of `rule` is tested for, from each oracle's `recorded` result.
    fn verdict(
        &mut self,
        rule: Option<&Rule>,
        input: &Input,
        recorded: &[(&str, &Recorded)],
    ) -> Expected {
        let traced: Vec<Access> = recorded
            .iter()
            .flat_map(|(_, r)| r.accesses.iter().copied())
            .collect();
        if !inside(input.state.regs[15], &traced) {
            return Expected::Skipped(Reason::Platform);
        }
        let f = rule.map(|r| r.fields_of(input.insn.word()));
        if rule.zip(f).is_some_and(|(r, f)| (r.writes_pc)(f)) && unaligned_word(&traced) {
            return Expected::Skipped(Reason::Unpredictable);
        }
        let plain: Vec<(String, Outcome)> = recorded
            .iter()
            .map(|(name, r)| ((*name).to_owned(), r.plain.clone()))
            .collect();
        if plain.iter().any(|(_, o)| unaligned_sp(o)) {
            return Expected::Skipped(Reason::Unpredictable);
        }
        let unmasked = input.state.with_masks((0, 0));
        if let Some((outcome, ruled)) =
            rule.and_then(|r| ruled_outcome(r, input, &unmasked, &plain))
        {
            return self.accept(rule, input, (0, 0), (outcome, Some(ruled)));
        }
        let agreed = agree(plain.iter().map(|(_, o)| o))
            .then(|| plain.into_iter().next().map(|(_, o)| o))
            .flatten();
        let Some(agreed) = agreed else {
            return Expected::Skipped(Reason::Disagree);
        };
        if platform_fault(&agreed) {
            return Expected::Skipped(Reason::Platform);
        }
        let masked: Option<Vec<&Outcome>> =
            recorded.iter().map(|(_, r)| r.masked.as_ref()).collect();
        let masked = masked.filter(|m| agree(m.iter().copied()));
        match masked.and_then(|m| m.first().copied().cloned()) {
            Some(outcome) => self.accept(rule, input, input.masks(), (outcome, None)),
            None => self.accept(rule, input, (0, 0), (agreed, None)),
        }
    }

    /// The expected outcome of `input` of `rule` with `masks`: the agreed `outcome`, or the one a rule set (`ruled`).
    /// An agreed outcome that isn't the one DDI0553 gives is `unexpected`, and listed: an undefined word's
    /// ([`undefined_outcome`]: an instruction the tables miss or one the oracles decode where DDI0553 has none), and
    /// the outcome a rule sets ([`crate::rules::Ruling`]).
    fn accept(
        &mut self,
        rule: Option<&Rule>,
        input: &Input,
        masks: (u32, u32),
        (outcome, ruled): (Outcome, Option<Ruled>),
    ) -> Expected {
        let state = input.state.with_masks(masks);
        let word = input.insn.word();
        let expected = match rule {
            None => {
                let expected = Outcome::Exception(undefined_outcome(input.insn));
                (outcome != expected).then(|| format!("{expected:?}"))
            }
            Some(rule) => rule
                .ruling(word, &state)
                .filter(|r| !r.gives(rule.fields_of(word), &state, &outcome))
                .map(|r| match r.exception() {
                    Some(exception) => format!("{:?}", Outcome::Exception(exception.clone())),
                    None => r.reason.to_owned(),
                }),
        };
        if let Some(expected) = expected {
            self.out.unexpected.push(format!(
                "{} {}: {outcome:?}, not {expected}",
                input.encoding, input.insn
            ));
            return Expected::Skipped(Reason::Unexpected);
        }
        Expected::Outcome(ExpectedOutcome {
            masks,
            outcome,
            ruled,
        })
    }
}

/// Whether every access of `traced` lies inside one of the regions of a case whose pc is `pc`.
fn inside(pc: u32, traced: &[Access]) -> bool {
    let regions = regions(pc);
    traced.iter().all(|a| {
        let end = u64::from(a.addr) + u64::from(a.size);
        regions
            .iter()
            .any(|&(start, stop)| a.addr >= start && end <= u64::from(stop))
    })
}

/// Whether the trace of a load of the pc has a word at an address that isn't a multiple of 4: the load is
/// UNPREDICTABLE.
fn unaligned_word(trace: &[Access]) -> bool {
    trace.iter().any(|a| a.size == 4 && a.addr % 4 != 0)
}

/// Whether an outcome is a fault of the oracles' memory map.
fn platform_fault(outcome: &Outcome) -> bool {
    matches!(
        outcome,
        Outcome::Exception(Exception::BusFault | Exception::MemManage | Exception::SecureFault)
    )
}

/// Whether `outcome` leaves bits 1:0 of SP set.
fn unaligned_sp(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Final(end) if end.regs[13] % 4 != 0)
}

/// Whether the outcomes agree.
fn agree<'o>(outcomes: impl Iterator<Item = &'o Outcome>) -> bool {
    let all: Vec<&Outcome> = outcomes.collect();
    all.windows(2).all(|w| w[0] == w[1])
}

/// The outcome `rule` sets the case `input` from `state` where the oracles disagree and one of them gives it, with the
/// others' outcomes.
fn ruled_outcome(
    rule: &Rule,
    input: &Input,
    state: &State,
    outcomes: &[(String, Outcome)],
) -> Option<(Outcome, Ruled)> {
    let word = input.insn.word();
    let ruling = rule.ruling(word, state)?;
    let f = rule.fields_of(word);
    let (given, others): (Vec<_>, Vec<_>) = outcomes
        .iter()
        .cloned()
        .partition(|(_, o)| ruling.gives(f, state, o));
    let (_, set) = given.first()?.clone();
    (!others.is_empty()).then(|| {
        let rule = format!("{} {}: {}", rule.instruction, rule.encoding, ruling.reason);
        let others = others.into_iter().collect();
        (set, Ruled { rule, others })
    })
}

#[cfg(test)]
mod tests;
