//! What the tables and the translator say of each word a plan asks of, asked once per word: whether the tables find the
//! plan's encoding, the translator's verdict at each of the [`PLACES`], and what the word is to a plan of each standing
//! ([`Probe`]). An encoding's plan of UNPREDICTABLE words asks of the words its plan asks of (its pass takes the same
//! choices, with its own values and edges), so it shares the plan's entries ([`super::Forbidden::of`]); a combination's
//! standing at a place is the plan's own memo ([`Plan::combo_stands`]), which rests on these.

use std::cell::RefCell;
use std::rc::Rc;

use sim_arch_armv8m::__private::Verdict;
use sim_arch_armv8m::Unpredictable;

use super::Plan;
use super::choose::Probe;
use super::memo::Map;
use crate::cases::{self, Left, PLACES, Position};
use crate::format::Insn;

/// Where a plan's words stand.
#[derive(Clone, Copy, Debug)]
pub(super) enum Standing {
    /// Where [`Set::stands`](crate::tables::Set::stands) says: a plan's.
    Stands,
    /// Where [`cases::unpredictable_by`] says: a plan of UNPREDICTABLE words'.
    Unpredictable,
    /// Where this predicate says: a test's.
    #[cfg(test)]
    Other(fn(Insn, Position) -> bool),
}

/// What is known of a word: whether the tables find the plan's encoding, the verdict at each of the [`PLACES`],
/// its probe to a plan of each standing but a test's, and whether it needs a pc that is a multiple of 4.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Said {
    found: Option<bool>,
    verdicts: [Option<Verdict>; 3],
    probes: [Option<Probe>; 2],
    aligned: Option<bool>,
}

/// The words an encoding's plans asked of. Shared by its two owners, the plan and its plan of UNPREDICTABLE words, whose
/// lifetimes no one structure bounds: a test keeps the second without the first.
pub(super) type Words = Rc<RefCell<Map<u32, Said>>>;

/// The index of `position` among the [`PLACES`], none past them.
const fn place(position: Position) -> Option<usize> {
    match position {
        Position::Outside => Some(0),
        Position::Left(Left::One) => Some(1),
        Position::Left(Left::Two) => Some(2),
        Position::Left(Left::Three | Left::Four) => None,
    }
}

impl Plan {
    /// Whether the tables find this encoding for `word`, asked once per word.
    pub(super) fn found_here(&self, word: u32) -> bool {
        let mut words = self.words.borrow_mut();
        let said = words.entry(word).or_default();
        *said
            .found
            .get_or_insert_with(|| self.set.found(self.insn(word)) == Some(self.at))
    }

    /// Whether `word` needs a pc that is a multiple of 4 ([`cases::needs_aligned_pc`]), asked once per word.
    pub(super) fn needs_aligned_pc(&self, word: u32) -> bool {
        let mut words = self.words.borrow_mut();
        let said = words.entry(word).or_default();
        *said
            .aligned
            .get_or_insert_with(|| cases::needs_aligned_pc(self.insn(word)))
    }

    /// The translator's verdict on `word` at `position` ([`Set::verdict_at`](crate::tables::Set::verdict_at)), asked once per word and place of the
    /// [`PLACES`].
    pub(super) fn verdict_at(&self, word: u32, position: Position) -> Verdict {
        let Some(p) = place(position) else {
            return self.set.verdict_at(self.insn(word), position);
        };
        let mut words = self.words.borrow_mut();
        let said = words.entry(word).or_default();
        *said.verdicts[p].get_or_insert_with(|| self.set.verdict_at(self.insn(word), position))
    }

    /// The UNPREDICTABLE case of `word` at `position`, by the translator's verdict.
    pub(super) fn case_of(&self, word: u32, position: Position) -> Option<Unpredictable> {
        match self.verdict_at(word, position) {
            Verdict::Unpredictable(case) => Some(case),
            Verdict::Undefined | Verdict::Instruction => None,
        }
    }

    /// Whether `insn` stands at `position` as the plan's standing says.
    pub(super) fn stands_at(&self, insn: Insn, position: Position) -> bool {
        match self.standing {
            Standing::Stands => {
                let verdict = self.verdict_at(insn.word(), position);
                self.set.stands(insn, verdict)
            }
            Standing::Unpredictable => {
                cases::unpredictable_by(insn, self.verdict_at(insn.word(), position))
            }
            #[cfg(test)]
            Standing::Other(standing) => standing(insn, position),
        }
    }

    /// Whether `word` stands outside an IT block as [`cases::stands_by`] says, whatever the plan's standing.
    pub(super) fn stands_outside(&self, word: u32) -> bool {
        let verdict = self.verdict_at(word, Position::Outside);
        // #[gamma::skip(expr.increment, reason = "beside the verdict it asks only whether the word is another extension's, which no word next to one of a plan's is")]
        self.set.stands(self.insn(word), verdict)
    }

    /// Whether `word` executes outside an IT block: the tables find this encoding, and the translator's verdict is an
    /// instruction ([`cases::executes_by`]), so that a word UNDEFINED by a field's value doesn't count.
    pub(super) fn executes(&self, word: u32) -> bool {
        self.found_here(word)
            && cases::executes_by(self.insn(word), self.verdict_at(word, Position::Outside))
    }

    /// What `word` is, asked once per word and standing: another encoding's where the tables don't find this one, else it
    /// stands where it stands at one of the [`PLACES`], so that a plan of UNPREDICTABLE words has those that only an IT
    /// block makes UNPREDICTABLE; a word that stands at one of them stands outside an IT block too.
    pub(super) fn probe(&self, word: u32) -> Probe {
        let standing = match self.standing {
            Standing::Stands => 0,
            Standing::Unpredictable => 1,
            #[cfg(test)]
            Standing::Other(_) => return self.probe_anew(word),
        };
        if let Some(probe) = self
            .words
            .borrow()
            .get(&word)
            .and_then(|s| s.probes[standing])
        {
            return probe;
        }
        let probe = self.probe_anew(word);
        self.words.borrow_mut().entry(word).or_default().probes[standing] = Some(probe);
        probe
    }

    /// [`Plan::probe`] of `word`, from the word's entries but its probe.
    fn probe_anew(&self, word: u32) -> Probe {
        let insn = self.insn(word);
        if !self.found_here(word) {
            Probe::Other
        } else if PLACES.iter().any(|&place| self.stands_at(insn, place)) {
            Probe::Stands
        } else {
            Probe::Unpredictable
        }
    }
}
