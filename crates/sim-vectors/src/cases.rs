//! The classes from the decode tables, where an instruction stands, the case that runs on the oracles, and the
//! undefined words: those the tables don't decode, and the outcome each must have.

use std::collections::BTreeSet;

use sim::desc::__private::Encoding;
use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::descriptions::TABLES;

use crate::design::{design, pairs_of};
use crate::format::{Exception, Insn, State};
use crate::items::Pair;
use crate::rules::{Fields, Rule, rule};

/// A class: a described instruction, one vector file, or the words the tables don't decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// The instruction of `Isa::INSTRUCTIONS` at this index.
    Described(usize),
    /// Words no encoding of the tables matches: UNDEFINSTR, NOCP in the coprocessor space.
    Undefined,
}

impl Class {
    /// Every class: the described instructions in the tables' order, then the undefined words.
    pub(crate) fn all() -> Vec<Self> {
        (0..Armv8m::INSTRUCTIONS.len())
            .map(Self::Described)
            .chain([Self::Undefined])
            .collect()
    }

    /// The name: the instruction's, or `undefined`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Described(i) => Armv8m::INSTRUCTIONS[i].name(),
            Self::Undefined => "undefined",
        }
    }

    /// The name as a file's: lower case, each run of other characters than letters and digits a `-`; `ADD
    /// (immediate)` is `add-immediate`.
    pub(crate) fn slug(self) -> String {
        let lower = self.name().to_ascii_lowercase();
        let words: Vec<&str> = lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect();
        words.join("-")
    }

    /// The class of `slug`.
    pub(crate) fn find(slug: &str) -> Option<Self> {
        Self::all().into_iter().find(|c| c.slug() == slug)
    }

    /// The names of its encodings: the instruction's, or `T16` and `T32` for the undefined words.
    pub(crate) fn encodings(self) -> Vec<&'static str> {
        match self {
            Self::Described(i) => Armv8m::INSTRUCTIONS[i]
                .encodings()
                .iter()
                .map(Encoding::name)
                .collect(),
            Self::Undefined => vec!["T16", "T32"],
        }
    }

    /// The rule of its encoding `e`; none for the undefined words.
    pub(crate) fn rule(self, e: usize) -> Option<&'static Rule> {
        match self {
            Self::Described(_) => rule(self.name(), self.encodings()[e]),
            Self::Undefined => None,
        }
    }
}

/// Where an instruction stands: outside an IT block, or with `n` instructions of the block left, itself included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// Outside an IT block.
    Outside,
    /// In one, `n` of 1 to 4 instructions left; 1 is the last.
    Left(u8),
}

/// Whether `rule` lets the word of `f` stand at `position`: not another extension's, not UNPREDICTABLE there, and a
/// pc write only last in an IT block.
pub(crate) fn allowed(rule: &Rule, f: Fields, position: Position) -> bool {
    let inside = position != Position::Outside;
    let not_last = matches!(position, Position::Left(2..));
    !((rule.foreign)(f)
        || (rule.unpredictable)(f)
        || inside && (rule.in_it)(f)
        || not_last && (rule.writes_pc)(f))
}

/// A case: the instruction, its encoding, and the state it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case {
    /// The encoding's name.
    pub(crate) encoding: &'static str,
    /// The instruction.
    pub(crate) insn: Insn,
    /// The state before it; PRIMASK and FAULTMASK 0, which the generator sets only where the case completes.
    pub(crate) state: State,
    /// The registers that hold an address, which shrinking keeps.
    pub(crate) keep: Vec<usize>,
}

/// What the tables find for `insn`.
pub(crate) fn found(insn: Insn) -> Option<(usize, usize)> {
    match insn {
        Insn::Narrow(hw) => TABLES.find16(hw),
        Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
    }
}

/// The words the tables don't decode, 16 or 32 bits, and no instruction the oracles implement ([`foreign`]): a covering of
/// their halfwords' free fields. 16 bits: the words, in their order, that show a pair of values of two of their four
/// nibbles that none before shows. 32 bits: the rows of the design of the first halfword's op (bits 12:11, 3 values), the
/// 3 bits below it, and its two low nibbles, and the second halfword's nibbles; a pair no such row shows gets the
/// first of the design's rows that is undefined once it has the pair.
pub(crate) fn undefined(wide: bool) -> Vec<Insn> {
    let free = |insn: &Insn| found(*insn).is_none() && !foreign(*insn);
    let mut shown: BTreeSet<Pair> = BTreeSet::new();
    if !wide {
        let nibbles = |w: u32| [12, 8, 4, 0].map(|at| (w >> at & 0xF) as usize);
        // Below the first halfword of 32 bits, 0b11101 in its top five bits.
        let words = (0..0xE800).filter(|&w| free(&Insn::from_word(w, false)));
        let new = words.filter(|&w| pairs_of(&nibbles(w)).filter(|p| shown.insert(*p)).count() > 0);
        return new.map(|w| Insn::from_word(w, false)).collect();
    }
    let rows = design(&WIDE);
    let mut out: Vec<Insn> = Vec::new();
    for row in &rows {
        if free(&wide_word(row)) {
            shown.extend(pairs_of(row));
            out.push(wide_word(row));
        }
    }
    for pair in rows.iter().flat_map(|row| pairs_of(row)) {
        if !shown.contains(&pair)
            && let Some(other) = with(&rows, pair).find(|r| free(&wide_word(r)))
        {
            shown.extend(pairs_of(&other));
            out.push(wide_word(&other));
        }
    }
    out
}

/// The values of the free fields of an undefined word of 32 bits.
const WIDE: [usize; 8] = [3, 8, 16, 16, 16, 16, 16, 16];

/// The word of the values of [`WIDE`].
fn wide_word(row: &[usize]) -> Insn {
    let fields = row.iter().zip([27, 24, 20, 16, 12, 8, 4, 0]);
    let word = fields.fold(0xE800_0000, |w, (&v, at)| {
        w + (u32::try_from(v).unwrap_or(0) << at)
    });
    Insn::from_word(word, true)
}

/// The rows `rows` with the levels of `pair`.
fn with(rows: &[Vec<usize>], (a, x, b, y): Pair) -> impl Iterator<Item = Vec<usize>> {
    rows.iter().map(move |row| {
        let mut other = row.clone();
        (other[a], other[b]) = (x, y);
        other
    })
}

/// The instructions the oracles implement and the tables leave out: SG, BXNS, and BLXNS, the Security Extension's,
/// and TT and TTT, which need none [DDI0553 rB.z §C2.4.254].
fn foreign(insn: Insn) -> bool {
    let w = insn.word();
    match insn {
        Insn::Narrow(_) => w & 0xFF07 == 0x4704,
        Insn::Wide(..) => w == 0xE97F_E97F || w & 0xFFF0_F03F == 0xE840_F000,
    }
}

/// The outcome the undefined word `insn` must have: NOCP in the coprocessor space (`hw1` 111x 11xx, but `hw1[9:8]`
/// 11, the MVE's vector instructions [DDI0553 rB.z §C2.3.1]), else UNDEFINSTR. A word the oracles agree on another
/// outcome isn't stored, as a case whose agreed outcome isn't the one its rule sets (`rules::Ruling`); the undefined
/// class has no rule, so the two checks stay apart.
pub(crate) fn undefined_outcome(insn: Insn) -> Exception {
    match insn {
        Insn::Wide(hw1, _) if hw1 & 0xEC00 == 0xEC00 && hw1 & 0x0300 != 0x0300 => Exception::NoCp,
        _ => Exception::UndefInstr,
    }
}

/// Whether the condition of the IT block's instruction passes, as ITSTATE and the flags of `xpsr` say [DDI0553 rB.z §C1.3.2
/// p.462, §E2.1.56 p.1945-1946].
pub(crate) fn condition_passed(xpsr: u32) -> bool {
    if xpsr & 0x0600_FC00 == 0 {
        return true; // no IT block
    }
    let flag = |bit: u32| xpsr >> bit & 1 == 1;
    let (n, z, c, v) = (flag(31), flag(30), flag(29), flag(28));
    // IT[7:5], the base condition, and IT[4], the inversion.
    let holds = match xpsr >> 13 & 0b111 {
        0 => z,
        1 => c,
        2 => n,
        3 => v,
        4 => c && !z,
        5 => n == v,
        6 => n == v && !z,
        _ => return true,
    };
    holds != flag(12)
}

#[cfg(test)]
mod tests;
