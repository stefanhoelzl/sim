//! A program of the plan, whichever part made it: a file by hand ([`super::plan`]), or one that the plan writes, of
//! the sweep ([`super::sweep`]) and of the families ([`super::family`], [`super::levels`], [`super::interrupts`],
//! [`super::ticks`]). The FPU's programs by hand are [`super::fp`]'s.

use std::borrow::Cow;
use std::collections::BTreeSet;

use super::claim::{self, Faults, Word, fp_state};
use super::plan::{OPEN, PROGRAMS, Program};
use super::rules::check;
use super::{active, family, fp, interrupts, levels, sweep, ticks};
use crate::format::programs::{End, Need, Outcome};

/// What a program shows, checked against the board's outcome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Claimed {
    /// Nothing: the manual leaves the outcome open.
    Open,
    /// The end alone, for the same reason.
    End(End),
    /// The end, every word of the log, the marks in their order and what it read between them, and the faults.
    Log(End, Cow<'static, [Word]>, Option<Faults>),
    /// A claim, and what the FPU holds at the end ([`fp_state`]).
    Fp(Box<Self>, String),
}

impl Claimed {
    /// The claim of a program that ends at BKPT 0 with `log` and `faults`.
    pub(crate) const fn log(log: Vec<Word>, faults: Option<Faults>) -> Self {
        Self::Log(End::Bkpt(0), Cow::Owned(log), faults)
    }

    /// Fails where `outcome` doesn't show it.
    pub(crate) fn check(&self, outcome: &Outcome) -> Result<(), String> {
        match self {
            Self::Open => Ok(()),
            Self::End(end) if outcome.end() == *end => Ok(()),
            Self::End(end) => Err(format!("the end {}, not {end}", outcome.end())),
            Self::Log(end, log, faults) => {
                match faults {
                    None => claim::no_fault(*end, outcome)?,
                    Some(faults) => faults.check(outcome)?,
                }
                claim::shown(*end, log, outcome)
            }
            Self::Fp(claim, state) => {
                claim.check(outcome)?;
                let left = fp_state(outcome);
                if left == *state {
                    Ok(())
                } else {
                    Err(format!("the FPU holds {left:?}, not {state:?}"))
                }
            }
        }
    }
}

/// Where a program's text comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// Its file, written by hand.
    Hand {
        /// The blocks that the plan says it needs.
        needs: BTreeSet<Need>,
        /// Whether its stack leaves the stack window.
        leaves_stack: bool,
    },
    /// The plan, which writes the file; the text gives the blocks.
    Plan(String),
}

/// A program of `inputs/<group>/<name>.s`.
#[derive(Clone, Debug)]
pub(crate) struct Case {
    /// Its name in the group.
    pub(crate) name: String,
    /// Its claim.
    pub(crate) claim: Claimed,
    /// The labels of the manual's statements that it shows [DDI0553 rB.z].
    pub(crate) shows: Vec<&'static str>,
    /// Its text's origin.
    pub(crate) source: Source,
}

impl Case {
    /// The blocks that it needs; none of a text that breaks a rule, which `inputs` refuses.
    pub(crate) fn needs(&self) -> BTreeSet<Need> {
        match &self.source {
            Source::Hand { needs, .. } => needs.clone(),
            Source::Plan(text) => check(text).map(|facts| facts.needs).unwrap_or_default(),
        }
    }

    /// Whether the plan lets its stack leave the stack window: no program that the plan writes.
    pub(crate) fn leaves_stack(&self) -> bool {
        matches!(&self.source, Source::Hand { leaves_stack, .. } if *leaves_stack)
    }

    /// The text of a program that the plan writes.
    pub(crate) fn text(&self) -> Option<&str> {
        match &self.source {
            Source::Hand { .. } => None,
            Source::Plan(text) => Some(text),
        }
    }
}

impl From<&Program> for Case {
    fn from(p: &Program) -> Self {
        Self {
            name: p.name.into(),
            claim: p.claim.clone(),
            shows: p.shows.to_vec(),
            source: Source::Hand {
                needs: p.needs.iter().copied().collect(),
                leaves_stack: p.leaves_stack,
            },
        }
    }
}

/// The text of a program that the plan writes: `about`, a sentence for its first lines, then `lines`, the heads of its
/// handlers among them.
pub(crate) fn text(about: &str, shared: &str, lines: &[String]) -> String {
    let head = format!(
        "@ {about}\n@ Written by ./x vectors programs inputs.\n    .include \"{shared}\"\n    PROGRAM\n"
    );
    let lines = lines.iter().flat_map(|l| ["    ", l.as_str(), "\n"]);
    [head.as_str()].into_iter().chain(lines).collect()
}

/// The groups that the plan writes, after those of the programs by hand.
pub(crate) const WRITTEN: [&str; 12] = [
    "sweep-scb",
    "sweep-nvic",
    "sweep-systick",
    "unprivileged",
    "due",
    "wake",
    "interrupts",
    "levels",
    "deep",
    "ticks",
    "active",
    "sweep-fp",
];

/// The programs of `group`.
pub(crate) fn of(group: &str) -> Vec<Case> {
    match group {
        "sweep-scb" => [sweep::cases(Need::Scb), sweep::transfers()].concat(),
        "sweep-nvic" => sweep::cases(Need::Nvic),
        "sweep-systick" => sweep::cases(Need::Systick),
        "unprivileged" => sweep::unprivileged(),
        "due" => family::due(),
        "wake" => family::wake(),
        "interrupts" => interrupts::cases(),
        "levels" => levels::levels(),
        "deep" => levels::deep(),
        "ticks" => ticks::cases(),
        "active" => active::cases(),
        "sweep-fp" => sweep::cases(Need::Fp),
        _ => {
            let hand = PROGRAMS.iter().chain(&OPEN).filter(|p| p.group == group);
            hand.map(Case::from).chain(fp::cases(group)).collect()
        }
    }
}
