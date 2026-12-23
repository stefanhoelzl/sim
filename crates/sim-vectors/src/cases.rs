//! The classes from the decode tables, where an instruction stands, the case that runs on the oracles, and the
//! undefined words: those the tables don't decode, and the outcome each must have.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use sim::desc::__private::Encoding;
use sim::desc::Isa as _;
use sim::time::Cycles1;
use sim_arch_armv8m::__private::{Verdict, verdict};
use sim_arch_armv8m::descriptions::TABLES;
use sim_arch_armv8m::{Armv8m, Armv8mConfig, PriorityBits};

use crate::design::{design, pairs_of};
use crate::format::{Insn, State, layout};
use crate::items::Pair;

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
}

/// Where an instruction stands: outside an IT block, or with `n` instructions of the block left, itself included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Position {
    /// Outside an IT block.
    Outside,
    /// In one, with this many instructions left.
    Left(Left),
}

/// The instructions of an IT block left, the instruction's own among them: 1, the last, to 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Left {
    /// The last.
    One = 1,
    /// The last but one.
    Two,
    /// Three.
    Three,
    /// Four, the first of a block of four.
    Four,
}

impl Left {
    /// Each, from the last.
    pub(crate) const ALL: [Self; 4] = [Self::One, Self::Two, Self::Three, Self::Four];

    /// How many.
    pub(crate) const fn count(self) -> u8 {
        self as u8
    }

    /// The lowest bit ITSTATE sets with this many instructions left: bit 3 of one, bit 0 of four.
    pub(crate) const fn mark(self) -> u8 {
        1 << (4 - self.count())
    }
}

/// Whether `insn`, whose verdict at its place is `verdict` ([`verdict_at`]), stands there, as the plan asks (the one
/// predicate, which a row of an UNPREDICTABLE word bypasses): no instruction of another extension the board implements
/// ([`foreign`]), and not UNPREDICTABLE by the translator's verdict at a pc that is a multiple of 4 and that place in an
/// IT block of EQ. An UNDEFINED word stands: it raises UNDEFINSTR. A plan asks the verdict once per word and place.
pub(crate) fn stands_by(insn: Insn, verdict: Verdict) -> bool {
    !foreign(insn) && !matches!(verdict, Verdict::Unpredictable(_))
}

/// Whether `insn`, whose verdict at its place is `verdict` ([`verdict_at`]), is UNPREDICTABLE there, as a plan of
/// UNPREDICTABLE words asks (specs/architecture/isa-vectors.md, "The rows of UNPREDICTABLE words"): no instruction of
/// another extension the board implements ([`foreign`]), and UNPREDICTABLE by the translator's verdict at a pc that is a multiple of 4 and that place in an IT
/// block of EQ.
pub(crate) fn unpredictable_by(insn: Insn, verdict: Verdict) -> bool {
    !foreign(insn) && matches!(verdict, Verdict::Unpredictable(_))
}

/// Whether `insn`, whose verdict outside an IT block is `verdict` ([`verdict_at`]), executes there at a pc that is a
/// multiple of 4: an instruction by the translator's verdict, neither UNDEFINED nor UNPREDICTABLE, and of no other
/// extension.
pub(crate) fn executes_by(insn: Insn, verdict: Verdict) -> bool {
    !foreign(insn) && verdict == Verdict::Instruction
}

/// The places a plan asks whether a word is its: outside an IT block, and the last and the last but one of a block, where
/// the cases that only an IT block shows arise (a write of the pc but as the last).
pub(crate) const PLACES: [Position; 3] = [
    Position::Outside,
    Position::Left(Left::One),
    Position::Left(Left::Two),
];

/// Whether `insn`, which stands outside an IT block, needs a pc that is a multiple of 4: UNPREDICTABLE at the pc plus 2
/// (LDRD (literal)).
pub(crate) fn needs_aligned_pc(insn: Insn) -> bool {
    unpredictable(insn, layout::CODE + 2, Position::Outside)
}

/// Whether the translator's verdict on `insn` at `pc` and `position` is UNPREDICTABLE.
fn unpredictable(insn: Insn, pc: u32, position: Position) -> bool {
    matches!(verdict_of(insn, pc, position), Verdict::Unpredictable(_))
}

/// The translator's verdict on `insn` at a pc that is a multiple of 4 and `position`: its UNPREDICTABLE case, if any,
/// and what [`stands_by`], [`unpredictable_by`], and [`executes_by`] read.
pub(crate) fn verdict_at(insn: Insn, position: Position) -> Verdict {
    verdict_of(insn, layout::CODE, position)
}

/// The translator's verdict on `insn` at `pc` and `position`.
fn verdict_of(insn: Insn, pc: u32, position: Position) -> Verdict {
    let halfwords = match insn {
        Insn::Narrow(hw) => [hw, 0],
        Insn::Wide(hw1, hw2) => [hw1, hw2],
    };
    let itstate = match position {
        Position::Outside => 0,
        // The condition EQ, with `left` instructions left.
        Position::Left(left) => left.mark(),
    };
    verdict(&ARCH, halfwords, pc, itstate)
}

/// The architecture of the verdict: the board's, with the DSP extension and four priority bits.
static ARCH: LazyLock<Armv8m> = LazyLock::new(|| {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let arch = Armv8m::new(config, |_| Cycles1::ONE);
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: one-cycle-costs a refill of one cycle per class fits a block's charge"
    )]
    arch.expect("one cycle per class")
});

/// An instruction the board implements and the decode tables leave out: no case of an encoding and no undefined word
/// has it.
#[derive(Clone, Copy, Debug)]
struct Foreign {
    /// Whether it is of 32 bits.
    wide: bool,
    /// The bits that tell it.
    mask: u32,
    /// Their values.
    value: u32,
}

/// The instructions of other extensions [DDI0553 rB.z]: SG, the Security Extension's (§C2.4.180); BXNS and BLXNS, its
/// too (bit 2 of BX and BLX, §C2.4.30, §C2.4.28); TT and its forms, which need no Security Extension (STREX's Rt 15,
/// §C2.4.254); VLLDM and VLSTM, the Security Extension's (in the coprocessor space, §C2.4.299, §C2.4.300); AUTG and
/// BXAUT, PACBTI's (SMMLA's Rd 15).
const FOREIGN: [Foreign; 5] = [
    Foreign {
        wide: true,
        mask: 0xFFFF_FFFF,
        value: 0xE97F_E97F,
    },
    Foreign {
        wide: false,
        mask: 0xFF07,
        value: 0x4704,
    },
    Foreign {
        wide: true,
        mask: 0xFFF0_F000,
        value: 0xE840_F000,
    },
    Foreign {
        wide: true,
        mask: 0xFFE0_FF00,
        value: 0xEC20_0A00,
    },
    Foreign {
        wide: true,
        mask: 0xFFF0_0FE0,
        value: 0xFB50_0F00,
    },
];

/// Whether `insn` is an instruction of another extension the board implements ([`FOREIGN`]).
pub(crate) fn foreign(insn: Insn) -> bool {
    let (wide, word) = (matches!(insn, Insn::Wide(..)), insn.word());
    FOREIGN
        .iter()
        .any(|f| f.wide == wide && word & f.mask == f.value)
}
/// A case: the instruction, its encoding, and the state it starts from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case {
    /// The encoding's name.
    pub(crate) encoding: &'static str,
    /// The instruction.
    pub(crate) insn: Insn,
    /// The state before it; PRIMASK and FAULTMASK 0, which the inputs set to the case's own ([`crate::plan::Prepared`]).
    pub(crate) state: State,
}

/// What the tables find for `insn`.
pub(crate) fn found(insn: Insn) -> Option<(usize, usize)> {
    match insn {
        Insn::Narrow(hw) => TABLES.find16(hw),
        Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
    }
}

/// The words the tables don't decode, 16 or 32 bits, and no instruction the board implements ([`foreign`]): a covering of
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

/// Whether the condition of the IT block's instruction passes: the format crate's, which the oracle routes by too.
pub(crate) use sim_vectors_format::condition_passed;

#[cfg(test)]
mod tests;
