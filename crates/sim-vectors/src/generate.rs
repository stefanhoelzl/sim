//! The generator: the cases of a class run on every oracle; agreeing outcomes become vectors, disagreements are shrunk
//! and recorded.
//!
//! Per encoding and position, the cases are the rows that cover every pair of two fields' value classes, and
//! `random` more in random classes; the undefined words get [`UNDEFINED_CASES`] each. A case first runs on the first
//! oracle, which traces its accesses; the bytes it touched, widened to aligned words, of random memory in large windows
//! around the pc, the data window, and R13 become the vector's blocks, and every oracle then runs on that state, so a
//! vector holds exactly what was compared. A case that touches memory outside the windows is dropped, as is one the
//! oracles agree raises a bus, memory-management, or secure fault (the oracles' memory map, not the instruction), and
//! one that loads the pc from an address that isn't a multiple of 4 (UNPREDICTABLE, which only the trace shows).
//! PRIMASK and FAULTMASK are 1 only in a case that completed with them 0 on both oracles: QEMU aborts on a lockup
//! (hw/intc/armv7m_nvic.c:665-673), and escalates an SVC that PRIMASK masks; the case then runs again with them drawn.
//! Where the encoding's rule sets an outcome and the oracles disagree with one of them giving it, the case is a vector
//! with that outcome, the rule and the others' outcomes in it, and a disagreement too.

use std::collections::BTreeMap;

use crate::cases::{
    Case, Class, POSITIONS, Position, UNDEFINED_CASES, draw_row, rows, unaligned_store_exclusive,
    undefined_outcome,
};
use crate::format::{
    Block, Disagreement, Exception, FORMAT, ISA, Insn, Outcome, Ruled, State, Vector, VectorFile,
};
use crate::oracle::{Access, Oracle, OracleError, layout};
use crate::rng::{Rng, hash};
use crate::rules::{Fields, Rule};

/// The settings of a run.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Config {
    /// The cases in random classes of each encoding at each position, besides the pairs of classes.
    pub(crate) random: usize,
    /// The seed, mixed with the class's name.
    pub(crate) seed: u64,
    /// The disagreements of each encoding shrunk and recorded; the rest are counted.
    pub(crate) records: usize,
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
    /// The cases tried.
    pub(crate) attempts: usize,
    /// The cases dropped: no word for the row, memory outside the windows, a platform fault, an unaligned load of
    /// the pc.
    pub(crate) rejected: usize,
    /// The cases whose agreed outcome isn't the one DDI0553 gives, each with both.
    pub(crate) unexpected: Vec<String>,
}

/// A run in progress: its settings, its random numbers, its class, and what it gave so far.
struct Run<'a> {
    config: &'a Config,
    rng: Rng,
    class: Class,
    slug: String,
    out: Generated,
}

/// The vectors of `class`. The first oracle must trace its accesses.
pub(crate) fn generate(
    class: Class,
    config: &Config,
    oracles: &mut [Box<dyn Oracle>],
) -> Result<Generated, OracleError> {
    let first = oracles
        .first()
        .ok_or_else(|| OracleError::Engine("no oracle".into()))?;
    if first.accesses().is_none() {
        return Err(OracleError::Engine(format!(
            "{} traces no accesses",
            first.name()
        )));
    }
    let mut run = Run {
        config,
        rng: Rng::new(config.seed ^ hash(class.name())),
        class,
        slug: class.slug(),
        out: Generated {
            file: VectorFile {
                format: FORMAT,
                class: class.name().into(),
                isa: ISA.into(),
                seed: config.seed,
                oracles: oracles.iter().map(|o| o.name().to_owned()).collect(),
                tests: Vec::new(),
            },
            disagreements: Vec::new(),
            counts: BTreeMap::new(),
            attempts: 0,
            rejected: 0,
            unexpected: Vec::new(),
        },
    };
    for e in 0..class.encodings().len() {
        for position in POSITIONS {
            run.position(e, position, oracles)?;
        }
    }
    Ok(run.out)
}

impl Run<'_> {
    /// The cases of the encoding `e` at `position`.
    fn position(
        &mut self,
        e: usize,
        position: Position,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<(), OracleError> {
        let plan: Vec<Option<Vec<usize>>> = match self.class.rule(e) {
            Some(rule) => rows(&mut self.rng, rule)
                .into_iter()
                .map(Some)
                .chain(std::iter::repeat_n(None, self.config.random))
                .collect(),
            None => vec![None; UNDEFINED_CASES],
        };
        for row in plan {
            self.out.attempts += 1;
            match draw_row(&mut self.rng, self.class, e, position, row.as_deref()) {
                Some(case) => self.case(&case, self.class.rule(e), oracles)?,
                None => self.out.rejected += 1,
            }
        }
        Ok(())
    }

    /// Runs `case` of `rule` on the oracles and keeps what it gives.
    fn case(
        &mut self,
        case: &Case,
        rule: Option<&Rule>,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<(), OracleError> {
        let Some((mut state, trace)) = self.prepare(case, oracles)? else {
            self.out.rejected += 1;
            return Ok(());
        };
        if rule.is_some_and(|r| (r.writes_pc)(Fields::new(case.insn.word(), r.pattern)))
            && unaligned_word(&trace)
        {
            self.out.rejected += 1;
            return Ok(());
        }
        let mut outcomes = run_all(oracles, &state, case.insn)?;
        if let Some((outcome, ruled)) = rule.and_then(|r| ruled_outcome(r, &outcomes)) {
            self.accept(case, rule, state.clone(), (outcome, Some(ruled)));
            return self.disagree(case, &state, oracles);
        }
        if agree(&outcomes) && platform_fault(&outcomes[0].1) {
            self.out.rejected += 1;
            return Ok(());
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
            self.accept(case, rule, state, (outcomes.swap_remove(0).1, None));
            return Ok(());
        }
        self.disagree(case, &state, oracles)
    }

    /// The state of `case` with the memory it touches, and the first oracle's accesses; `None` where it touched
    /// memory outside the windows.
    fn prepare(
        &mut self,
        case: &Case,
        oracles: &mut [Box<dyn Oracle>],
    ) -> Result<Option<(State, Vec<Access>)>, OracleError> {
        let windows = windows(&mut self.rng, &case.state, case.insn);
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

    /// Stores the vector of `case` of `rule` from `state` with the agreed `outcome`, or the one a rule set (`ruled`).
    /// An outcome the oracles agree on that isn't the one DDI0553 gives is no vector: it is listed. Three checks give
    /// that outcome, apart: an undefined word's ([`undefined_outcome`]: an instruction the tables miss or one the
    /// oracles decode where DDI0553 has none), the outcome a rule sets ([`crate::rules::Ruling`]), and an unaligned
    /// store-exclusive's ([`unaligned_store_exclusive`]).
    fn accept(
        &mut self,
        case: &Case,
        rule: Option<&Rule>,
        state: State,
        (outcome, ruled): (Outcome, Option<Ruled>),
    ) {
        let tests = &mut self.out.file.tests;
        let name = format!(
            "{}/{:04} {} {}",
            self.slug,
            tests.len(),
            case.encoding,
            case.insn
        );
        let unaligned = |r| unaligned_store_exclusive(r, case.insn, &state);
        let must = match (self.class, rule.and_then(|r| r.outcome)) {
            (Class::Undefined, _) => Some(undefined_outcome(case.insn)),
            (_, Some(ruling)) => Some(ruling.exception.clone()),
            _ if rule.is_some_and(unaligned) => Some(Exception::Unaligned),
            _ => None,
        };
        if let Some(expected) = must
            .map(Outcome::Exception)
            .filter(|expected| outcome != *expected)
        {
            self.out.unexpected.push(format!(
                "{} {}: {outcome:?}, not {expected:?}",
                case.encoding, case.insn
            ));
            self.out.rejected += 1;
            return;
        }
        tests.push(Vector {
            name,
            encoding: case.encoding.into(),
            insn: case.insn,
            initial: state,
            outcome,
            ruled,
        });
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
            id: format!("{}-s{}-{}-{n}", self.slug, self.config.seed, case.encoding),
            class: self.class.name().into(),
            encoding: case.encoding.into(),
            insn: case.insn,
            initial: shrunk,
            outcomes: outcomes.into_iter().collect(),
        });
        Ok(())
    }
}

/// Whether the trace of a load of the pc has a word at an address that isn't a multiple of 4: the load is
/// UNPREDICTABLE.
fn unaligned_word(trace: &[Access]) -> bool {
    trace.iter().any(|a| a.size == 4 && a.addr % 4 != 0)
}

/// Random memory around the pc (the instruction in place), the data window, and R13.
fn windows(rng: &mut Rng, state: &State, insn: Insn) -> Vec<Block> {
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
                data.extend_from_slice(&rng.operand().to_le_bytes());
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

/// The outcome `rule` sets where the oracles disagree and one of them gives it, with the others' outcomes.
fn ruled_outcome(rule: &Rule, outcomes: &[(String, Outcome)]) -> Option<(Outcome, Ruled)> {
    let ruling = rule.outcome?;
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
mod tests;
