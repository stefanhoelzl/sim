//! The generator: the rows of each encoding's plan ([`crate::plan`]) run on every oracle; agreeing outcomes become
//! vectors named after their rows, disagreements are shrunk and recorded.
//!
//! A row's case first runs on the first oracle, which traces its accesses; the bytes it touched, widened to aligned
//! words, of memory in large windows around the pc, the data window, and R13 become the vector's blocks, and every
//! oracle then runs on that state, so a vector holds exactly what was compared. The windows hold the edge of a load's
//! memory column in every word, else random words. A case that touches memory outside the windows is dropped, as is
//! one the oracles agree raises a bus, memory-management, or secure fault (the oracles' memory map, not the
//! instruction), one that loads the pc from an address that isn't a multiple of 4 (UNPREDICTABLE, which only the
//! trace shows), and one that leaves bits 1:0 of SP set (UNPREDICTABLE [DDI0553 rB.z §C1.4.4 p.469 RDSDB]). PRIMASK
//! and FAULTMASK are 1 only in a case that completed with them 0 on both oracles: QEMU aborts on a lockup
//! (hw/intc/armv7m_nvic.c:665-673), and escalates an SVC that PRIMASK masks; the case then runs again with them drawn.
//! Where DDI0553 gives a case's outcome ([`crate::rules::Ruling`]) and the oracles disagree with one of them giving it,
//! the case is a vector with that outcome, the rule and the others' outcomes in it, and a disagreement too.
//!
//! A row tries [`ATTEMPTS`] cases, each with other irregular values, until one is a vector; it stops at its first
//! known cause: a disagreement, or an agreed outcome other than DDI0553's. A pair whose rows gave no vector gets
//! [`AGAIN`] rows of its own, each tried as often; what stays without a vector is left, with its reasons.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::cases::{Case, Class, undefined, undefined_outcome};
use crate::format::{
    Block, Disagreement, Exception, Insn, Outcome, Ruled, SPSEL, State, Vector, VectorFile, XPSR_T,
};
use crate::items::{Pair, pairs};
use crate::oracle::{Access, Oracle, OracleError, layout};
use crate::plan::{Plan, Prepared, Row, Triple};
use crate::rng::{Rng, hash};
use crate::rules::{Fields, Rule};

/// The cases a row tries before it has no vector.
pub(crate) const ATTEMPTS: u32 = 8;

/// The rows of a pair whose rows gave no vector.
pub(crate) const AGAIN: usize = 4;

/// The undefined words of each width.
const UNDEFINED: u32 = 64;

/// The settings of a run.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Config<'a> {
    /// The disagreements of each encoding shrunk and recorded; the rest are counted.
    pub(crate) records: usize,
    /// Whether another class of the run failed: the class ends at its next case.
    pub(crate) stop: &'a AtomicBool,
}

/// How many of the claimed pairs or triples a run's vectors show, and how many are left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    /// Those a vector shows.
    pub(crate) shown: usize,
    /// Those no vector shows.
    pub(crate) left: usize,
    /// All.
    pub(crate) of: usize,
}

/// What a run gave.
#[derive(Debug)]
pub(crate) struct Generated {
    /// The vectors.
    pub(crate) file: VectorFile,
    /// The recorded disagreements, shrunk.
    pub(crate) disagreements: Vec<Disagreement>,
    /// The disagreeing cases of each encoding, recorded or not.
    pub(crate) counts: BTreeMap<String, usize>,
    /// The rows tried, the replacements of lost pairs but.
    pub(crate) rows: usize,
    /// The replacements of lost pairs tried.
    pub(crate) again: usize,
    /// The cases tried.
    pub(crate) attempts: usize,
    /// The cases that gave neither a vector nor a disagreement: dropped, or with an outcome other than DDI0553's.
    pub(crate) rejected: usize,
    /// The cases whose agreed outcome isn't the one DDI0553 gives, each with both.
    pub(crate) unexpected: Vec<String>,
    /// The pairs no vector shows though a row can: the encoding, the pair, the reasons of its rows' cases.
    pub(crate) left: Vec<String>,
    /// Per encoding, the pairs and triples no row can show, by reason.
    pub(crate) never: Vec<String>,
    /// The pairs of every two columns.
    pub(crate) pairs: Count,
    /// The triples of an operation with two edges.
    pub(crate) triples: Count,
}

/// What became of a case.
#[derive(Debug)]
enum Fate {
    /// A vector; a disagreement too, where a rule set its outcome.
    Vector(Box<Vector>),
    /// Dropped, with the reason.
    Dropped(&'static str),
    /// The oracles agree on another outcome than DDI0553's, both in the line.
    Unexpected(String),
    /// The oracles disagree from this state.
    Disagreement(Box<State>),
}

/// A run in progress: its settings, its class, the random numbers of the case at hand, and what it gave so far.
struct Run<'a> {
    config: &'a Config<'a>,
    rng: Rng,
    class: Class,
    slug: String,
    out: Generated,
}

/// The vectors of `class`. The first oracle must trace its accesses.
pub(crate) fn generate(
    class: Class,
    config: &Config<'_>,
    oracles: &mut [Box<dyn Oracle>],
) -> Result<Generated, OracleError> {
    let rules: Vec<Option<Rule>> = (0..class.encodings().len())
        .map(|e| class.rule(e).copied())
        .collect();
    generate_rules(class, &rules, config, oracles)
}

/// The vectors of `class` with `rules`, one for each of its encodings (none for the undefined words).
pub(crate) fn generate_rules(
    class: Class,
    rules: &[Option<Rule>],
    config: &Config<'_>,
    oracles: &mut [Box<dyn Oracle>],
) -> Result<Generated, OracleError> {
    let mut run = Run::new(class, config, oracles)?;
    for (e, rule) in rules.iter().enumerate() {
        match rule {
            Some(rule) => run.encoding(&Plan::new(class, e, rule), oracles)?,
            None => run.undefined(e, oracles)?,
        }
    }
    Ok(run.out)
}

/// The reasons of a row's cases that gave no vector, counted.
type Reasons = BTreeMap<&'static str, usize>;

/// A row's end: a vector, or the reasons of its cases.
type Ended = Result<(), Reasons>;

impl<'a> Run<'a> {
    /// The run of `class`, nothing tried yet.
    fn new(
        class: Class,
        config: &'a Config<'a>,
        oracles: &[Box<dyn Oracle>],
    ) -> Result<Self, OracleError> {
        let first = oracles
            .first()
            .ok_or_else(|| OracleError::Engine("no oracle".into()))?;
        if first.accesses().is_none() {
            return Err(OracleError::Engine(format!(
                "{} traces no accesses",
                first.name()
            )));
        }
        Ok(Self {
            config,
            rng: Rng::new(0),
            class,
            slug: class.slug(),
            out: Generated {
                file: VectorFile {
                    class: class.name().into(),
                    oracles: oracles.iter().map(|o| o.name().to_owned()).collect(),
                    tests: Vec::new(),
                },
                disagreements: Vec::new(),
                counts: BTreeMap::new(),
                rows: 0,
                again: 0,
                attempts: 0,
                rejected: 0,
                unexpected: Vec::new(),
                left: Vec::new(),
                never: Vec::new(),
                pairs: Count::default(),
                triples: Count::default(),
            },
        })
    }

    /// The rows of `plan`: the design's, the replacements of the pairs they lost, the triples', and the others.
    fn encoding(
        &mut self,
        plan: &Plan<'_>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<(), OracleError> {
        let design = plan.design();
        let triples = plan.triples(&design.rows);
        let others = plan.others();
        let mut shown: BTreeSet<Pair> = BTreeSet::new();
        let mut lost: BTreeMap<Pair, Reasons> = BTreeMap::new();
        let mut vectors: Vec<&Row> = Vec::new();
        for row in &design.rows {
            self.out.rows += 1;
            let pairs = plan.shows(row).unwrap_or_default();
            match self.row(plan, row, oracles)? {
                Ok(()) => {
                    shown.extend(pairs);
                    vectors.push(row);
                }
                Err(reasons) => lost.extend(pairs.into_iter().map(|p| (p, reasons.clone()))),
            }
        }
        let again = self.again(plan, &mut shown, lost, oracles)?;
        for row in triples.rows.iter().chain(&others) {
            self.out.rows += 1;
            if self.row(plan, row, oracles)?.is_ok() {
                vectors.push(row);
            }
        }
        self.count(plan, &design.left, &shown, (&triples, &vectors, &again));
        Ok(())
    }

    /// The replacements of the `lost` pairs no vector shows yet: [`AGAIN`] rows each, until one is a vector; those
    /// still without one are left, with the reasons of their first rows' cases. The rows that gave vectors.
    fn again(
        &mut self,
        plan: &Plan<'_>,
        shown: &mut BTreeSet<Pair>,
        lost: BTreeMap<Pair, Reasons>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Vec<Row>, OracleError> {
        let mut rows = Vec::new();
        for (pair, reasons) in lost {
            if shown.contains(&pair) {
                continue;
            }
            if let Some(row) = self.again_rows(plan, pair, oracles)? {
                shown.extend(plan.shows(&row).unwrap_or_default());
                rows.push(row);
                continue;
            }
            let why: Vec<String> = reasons.iter().map(|(r, n)| format!("{n} {r}")).collect();
            let (encoding, name) = (plan.rule().encoding, plan.pair_name(pair));
            self.out
                .left
                .push(format!("{encoding} {name}: {}", why.join(", ")));
        }
        Ok(rows)
    }

    /// The first of the [`AGAIN`] rows of `pair` that gives a vector.
    fn again_rows(
        &mut self,
        plan: &Plan<'_>,
        pair: Pair,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Option<Row>, OracleError> {
        for row in (0..AGAIN).map_while(|n| plan.again(pair, n)) {
            self.out.again += 1;
            if self.row(plan, &row, oracles)?.is_ok() {
                return Ok(Some(row));
            }
        }
        Ok(None)
    }

    /// Counts the pairs and the triples of `plan` that the rows with vectors show, and names those no row can show.
    fn count(
        &mut self,
        plan: &Plan<'_>,
        never: &[(Pair, &'static str)],
        shown: &BTreeSet<Pair>,
        (triples, vectors, again): (&crate::plan::Triples, &[&Row], &[Row]),
    ) {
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
            .copied()
            .chain(again)
            .flat_map(|row| plan.triples_of(row))
            .filter(|t| wanted.contains(t))
            .collect();
        self.out.triples.of += wanted.len();
        self.out.triples.shown += by_vectors.len();
        self.out.triples.left += wanted.len() - by_vectors.len();
        let mut reasons: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, why) in never {
            *reasons.entry(why).or_default() += 1;
        }
        let mut lines: Vec<String> = reasons
            .iter()
            .map(|(why, n)| format!("{n} pairs: {why}"))
            .collect();
        if !triples.left.is_empty() {
            lines.push(format!(
                "{} triples: {}",
                triples.left.len(),
                triples.left[0].1
            ));
        }
        if !lines.is_empty() {
            self.out
                .never
                .push(format!("{}: {}", plan.rule().encoding, lines.join(", ")));
        }
    }

    /// Runs the cases of `row` until one is a vector, at most [`ATTEMPTS`], or one stops it. Every row run stands:
    /// the design's, the triples', the others', and the replacements are rows of standing words.
    fn row(
        &mut self,
        plan: &Plan<'_>,
        row: &Row,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Ended, OracleError> {
        let mut reasons = BTreeMap::new();
        for prepared in (0..ATTEMPTS).map_while(|attempt| plan.case(row, attempt)) {
            self.out.attempts += 1;
            let reason = match self.prepared(&prepared, &row.name, Some(plan.rule()), oracles)? {
                None => return Ok(Ok(())),
                Some(stop @ ("oracles disagree" | "not DDI0553's outcome")) => {
                    *reasons.entry(stop).or_default() += 1;
                    break;
                }
                Some(reason) => reason,
            };
            *reasons.entry(reason).or_default() += 1;
        }
        Ok(Err(reasons))
    }

    /// Runs `p`, the case of the row `name` of `rule`, and keeps what it gives: `None` where it is a vector, else
    /// why not.
    fn prepared(
        &mut self,
        p: &Prepared,
        name: &str,
        rule: Option<&Rule>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Option<&'static str>, OracleError> {
        self.rng = Rng::new(p.seed);
        match self.case(&p.case, rule, p.fill, oracles)? {
            Fate::Vector(mut vector) => {
                vector.name = name.into();
                let ruled = vector.ruled.is_some().then(|| vector.initial.clone());
                self.out.file.tests.push(*vector);
                if let Some(state) = ruled {
                    self.disagree(&p.case, &state, oracles)?;
                }
                Ok(None)
            }
            Fate::Dropped(reason) => {
                self.out.rejected += 1;
                Ok(Some(reason))
            }
            Fate::Unexpected(line) => {
                self.out.unexpected.push(line);
                self.out.rejected += 1;
                Ok(Some("not DDI0553's outcome"))
            }
            Fate::Disagreement(state) => {
                self.disagree(&p.case, &state, oracles)?;
                Ok(Some("oracles disagree"))
            }
        }
    }

    /// The undefined words of the encoding `e` (`T16`, `T32`): [`UNDEFINED`] each, one in 8 last in an IT block of AL,
    /// the others outside one, so that no condition skips them.
    fn undefined(&mut self, e: usize, oracles: &mut [Box<dyn Oracle>]) -> Result<(), OracleError> {
        for i in 0..UNDEFINED {
            let id = format!("undefined {e} {i}");
            let insn = undefined(&mut Rng::new(hash(&id)), e == 1);
            let mut rng = Rng::new(hash(&format!("{id}/state")));
            let mut regs = [0; 16];
            for r in &mut regs {
                *r = rng.next_u32();
            }
            let stack = |rng: &mut Rng| layout::STACK + 0x600 + 4 * rng.below(0x100);
            let (msp, psp, control) = (stack(&mut rng), stack(&mut rng), rng.below(4));
            regs[13] = if control & SPSEL == 0 { msp } else { psp };
            regs[15] = layout::CODE + 0x2000 + 2 * rng.below((layout::CODE_SIZE - 0x4000) / 2);
            // ITSTATE 0xE8, AL and the last of its block: IT[7:2] at bits 15:10.
            let it = if i % 8 == 7 { 0x3A << 10 } else { 0 };
            let state = State {
                regs,
                xpsr: rng.next_u32() & 0xF80F_0000 | XPSR_T | it,
                msp,
                psp,
                primask: 0,
                faultmask: 0,
                basepri: rng.below(16) << 4,
                control,
                mem: Vec::new(),
                exclusive: None,
            };
            let case = Case {
                encoding: Class::Undefined.encodings()[e],
                insn,
                state,
                keep: Vec::new(),
            };
            let prepared = Prepared {
                case,
                fill: None,
                seed: hash(&format!("{id}/rest")),
            };
            self.out.rows += 1;
            self.out.attempts += 1;
            self.prepared(&prepared, &format!("{i:02x}"), None, oracles)?;
        }
        Ok(())
    }

    /// Runs `case` of `rule` on the oracles, the windows' words `fill` where it is an edge.
    fn case(
        &mut self,
        case: &Case,
        rule: Option<&Rule>,
        fill: Option<u32>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Fate, OracleError> {
        if self.config.stop.load(Ordering::Relaxed) {
            return Err(OracleError::Stopped);
        }
        let Some((mut state, trace)) = self.prepare(case, fill, oracles)? else {
            return Ok(Fate::Dropped("outside the windows"));
        };
        if rule.is_some_and(|r| (r.writes_pc)(Fields::new(case.insn.word(), r.pattern)))
            && unaligned_word(&trace)
        {
            return Ok(Fate::Dropped("unaligned pc load"));
        }
        let mut outcomes = run_all(oracles, &state, case.insn)?;
        if outcomes.iter().any(|(_, o)| unaligned_sp(o)) {
            return Ok(Fate::Dropped("SP not a multiple of 4"));
        }
        if let Some((outcome, ruled)) =
            rule.and_then(|r| ruled_outcome(r, case.insn, &state, &outcomes))
        {
            return Ok(accept(case, rule, state, (outcome, Some(ruled))));
        }
        if agree(&outcomes) && platform_fault(&outcomes[0].1) {
            return Ok(Fate::Dropped("platform fault"));
        }
        if agree(&outcomes) && matches!(outcomes[0].1, Outcome::Final(_)) {
            let (primask, faultmask) = (
                u32::from(self.rng.chance(50)),
                u32::from(self.rng.chance(50)),
            );
            if primask | faultmask == 1 {
                state = State {
                    primask,
                    faultmask,
                    ..state
                };
                outcomes = run_all(oracles, &state, case.insn)?;
            }
        }
        if agree(&outcomes) {
            return Ok(accept(case, rule, state, (outcomes.swap_remove(0).1, None)));
        }
        Ok(Fate::Disagreement(Box::new(state)))
    }

    /// The state of `case` with the memory it touches, and the first oracle's accesses; `None` where it touched
    /// memory outside the windows.
    fn prepare(
        &mut self,
        case: &Case,
        fill: Option<u32>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Option<(State, Vec<Access>)>, OracleError> {
        let windows = windows(&mut self.rng, &case.state, case.insn, fill);
        let first = &mut oracles[0];
        first.step(&case.state, case.insn)?;
        let trace = first.accesses().unwrap_or_default().to_vec();
        Ok(reduce(&windows, &trace).map(|mem| {
            let state = State {
                mem,
                ..case.state.clone()
            };
            (state, trace)
        }))
    }

    /// Counts the disagreement of `case` from `state` and records it, shrunk, unless its encoding has its records.
    fn disagree(
        &mut self,
        case: &Case,
        state: &State,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<(), OracleError> {
        let seen = self.out.counts.entry(case.encoding.into()).or_insert(0);
        *seen += 1;
        let n = *seen;
        if n > self.config.records {
            return Ok(());
        }
        let shrunk = shrink(state, case, oracles)?;
        let outcomes = run_all(oracles, &shrunk, case.insn)?;
        self.out.disagreements.push(Disagreement {
            id: format!("{}-{}-{n}", self.slug, case.encoding),
            class: self.class.name().into(),
            encoding: case.encoding.into(),
            insn: case.insn,
            initial: shrunk,
            outcomes: outcomes.into_iter().collect(),
        });
        Ok(())
    }
}

/// The vector of `case` of `rule` from `state` with the agreed `outcome`, or the one a rule set (`ruled`), its name
/// the caller's. An outcome the oracles agree on that isn't the one DDI0553 gives is no vector: it is listed. Two
/// checks give that outcome, apart: an undefined word's ([`undefined_outcome`]: an instruction the tables miss or one
/// the oracles decode where DDI0553 has none), and the outcome a rule sets ([`crate::rules::Ruling`]).
fn accept(
    case: &Case,
    rule: Option<&Rule>,
    state: State,
    (outcome, ruled): (Outcome, Option<Ruled>),
) -> Fate {
    let must = match rule {
        None => Some(undefined_outcome(case.insn)),
        Some(rule) => rule
            .ruling(case.insn.word(), &state)
            .map(|r| r.exception.clone()),
    };
    if let Some(expected) = must
        .map(Outcome::Exception)
        .filter(|expected| outcome != *expected)
    {
        return Fate::Unexpected(format!(
            "{} {}: {outcome:?}, not {expected:?}",
            case.encoding, case.insn
        ));
    }
    Fate::Vector(Box::new(Vector {
        name: String::new(),
        encoding: case.encoding.into(),
        insn: case.insn,
        initial: state,
        outcome,
        ruled,
    }))
}

/// Whether the trace of a load of the pc has a word at an address that isn't a multiple of 4: the load is
/// UNPREDICTABLE.
fn unaligned_word(trace: &[Access]) -> bool {
    trace.iter().any(|a| a.size == 4 && a.addr % 4 != 0)
}

/// Memory around the pc (the instruction in place), the data window, and R13: every word `fill`, else random words.
fn windows(rng: &mut Rng, state: &State, insn: Insn, fill: Option<u32>) -> Vec<Block> {
    let pc = state.regs[15];
    let spans = [
        ((pc & !3) - 0x1010, 0x2030),
        (layout::DATA + layout::DATA_SIZE / 2 - 0x2400, 0x4800),
        ((state.regs[13] & !3) - 0x1100, 0x2200),
    ];
    let mut windows: Vec<Block> = spans
        .iter()
        .map(|&(addr, len)| {
            let mut data = Vec::with_capacity(len);
            for _ in 0..len / 4 {
                let word = fill.unwrap_or_else(|| rng.next_u32());
                data.extend_from_slice(&word.to_le_bytes());
            }
            Block { addr, data }
        })
        .collect();
    let at = (pc - windows[0].addr) as usize;
    let code = insn.bytes();
    windows[0].data[at..at + code.len()].copy_from_slice(&code);
    windows
}

/// Word-aligned blocks covering `accesses` with the bytes of `windows`; `None` if an access is outside them.
fn reduce(windows: &[Block], accesses: &[Access]) -> Option<Vec<Block>> {
    let mut ranges: Vec<(u64, u64)> = accesses
        .iter()
        .map(|a| {
            (
                u64::from(a.addr & !3),
                (u64::from(a.addr) + u64::from(a.size) + 3) & !3,
            )
        })
        .collect();
    ranges.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::new();
    for (start, end) in ranges {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    merged
        .into_iter()
        .map(|(start, end)| {
            let w = windows
                .iter()
                .find(|w| u64::from(w.addr) <= start && end <= w.end())?;
            // Inside a window: the offsets fit a `usize`, the start a `u32`.
            let offset = |a: u64| usize::try_from(a - u64::from(w.addr)).unwrap_or_default();
            Some(Block {
                addr: u32::try_from(start).unwrap_or_default(),
                data: w.data[offset(start)..offset(end)].to_vec(),
            })
        })
        .collect()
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

/// Each oracle's outcome of `insn` from `state`, with its name.
fn run_all(
    oracles: &mut [Box<dyn Oracle>],
    state: &State,
    insn: Insn,
) -> Result<Vec<(String, Outcome)>, OracleError> {
    oracles
        .iter_mut()
        .map(|o| Ok((o.name().to_owned(), o.step(state, insn)?)))
        .collect()
}

/// The outcome `rule` sets the case of `insn` from `state` where the oracles disagree and one of them gives it, with the
/// others' outcomes.
fn ruled_outcome(
    rule: &Rule,
    insn: Insn,
    state: &State,
    outcomes: &[(String, Outcome)],
) -> Option<(Outcome, Ruled)> {
    let ruling = rule.ruling(insn.word(), state)?;
    let set = Outcome::Exception(ruling.exception.clone());
    let others: BTreeMap<String, Outcome> = outcomes
        .iter()
        .filter(|(_, o)| *o != set)
        .cloned()
        .collect();
    (!others.is_empty() && others.len() < outcomes.len()).then(|| {
        let rule = format!("{} {}: {}", rule.instruction, rule.encoding, ruling.reason);
        (set, Ruled { rule, others })
    })
}

/// Whether the oracles agree.
fn agree(outcomes: &[(String, Outcome)]) -> bool {
    outcomes.windows(2).all(|w| w[0].1 == w[1].1)
}

/// Whether the oracles still disagree on `state`, with the first oracle's accesses inside its blocks.
fn still_disagrees(
    oracles: &mut [Box<dyn Oracle>],
    state: &State,
    insn: Insn,
) -> Result<bool, OracleError> {
    let outcomes = run_all(oracles, state, insn)?;
    let inside = oracles[0]
        .accesses()
        .unwrap_or_default()
        .iter()
        .all(|a| state.mem.iter().any(|b| b.contains(a.addr, a.size)));
    Ok(inside && !agree(&outcomes))
}

/// The simplifications of a shrink, at most.
const SHRINK_STEPS: usize = 64;

/// `state` simplified while the oracles still disagree: the operand registers (not SP, the pc, or those `case`
/// keeps), the flags, and the special registers.
fn shrink(
    state: &State,
    case: &Case,
    oracles: &mut [Box<dyn Oracle>],
) -> Result<State, OracleError> {
    let mut best = state.clone();
    'simpler: for _ in 0..SHRINK_STEPS {
        for candidate in candidates(&best, &case.keep) {
            if still_disagrees(oracles, &candidate, case.insn)? {
                best = candidate;
                continue 'simpler;
            }
        }
        break;
    }
    Ok(best)
}

/// The states one step simpler than `state`: an operand register's first simpler value, a set flag cleared, a set
/// special register cleared (CONTROL with R13 the main stack).
fn candidates(state: &State, keep: &[usize]) -> Vec<State> {
    let mut out = Vec::new();
    for r in (0..15).filter(|r| *r != 13 && !keep.contains(r)) {
        for v in simpler_values(state.regs[r]) {
            let mut c = state.clone();
            c.regs[r] = v;
            out.push(c);
        }
    }
    for bit in (16..20)
        .chain(27..32)
        .filter(|bit| state.xpsr & 1 << bit != 0)
    {
        out.push(State {
            xpsr: state.xpsr & !(1 << bit),
            ..state.clone()
        });
    }
    let cleared = [
        (state.primask != 0).then(|| State {
            primask: 0,
            ..state.clone()
        }),
        (state.faultmask != 0).then(|| State {
            faultmask: 0,
            ..state.clone()
        }),
        (state.basepri != 0).then(|| State {
            basepri: 0,
            ..state.clone()
        }),
        (state.control != 0).then(|| {
            let mut c = State {
                control: 0,
                ..state.clone()
            };
            c.regs[13] = c.msp;
            c
        }),
    ];
    out.extend(cleared.into_iter().flatten());
    out
}

/// The values strictly simpler than `v` (fewer set bits, then smaller), simplest first.
fn simpler_values(v: u32) -> Vec<u32> {
    let mut out: Vec<u32> = [
        0,
        1,
        0x8000_0000,
        0x7FFF_FFFF,
        v >> 16,
        v >> 8,
        v >> 1,
        v & 0xFFFF,
        v & 0xFF,
        v & v.wrapping_sub(1),
    ]
    .into_iter()
    .filter(|c| (c.count_ones(), *c) < (v.count_ones(), v))
    .collect();
    out.sort_by_key(|c| (c.count_ones(), *c));
    out.dedup();
    out
}

#[cfg(test)]
mod ruled;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_rows;
