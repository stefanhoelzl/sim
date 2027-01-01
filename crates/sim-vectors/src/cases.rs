//! The classes from the decode tables, where an instruction stands, the case that runs on the oracles, and the
//! undefined words: those the tables don't decode, and the outcome each must have.

use std::collections::BTreeSet;

use sim::desc::__private::Encoding;
use sim_arch_armv8m::__private::Verdict;
#[cfg(test)]
use {
    sim::desc::Isa as _,
    sim_arch_armv8m::{Armv8m, descriptions::TABLES},
};

use crate::design::{design, pairs_of};
use crate::format::{Insn, State, layout};
use crate::items::Pair;
use crate::tables::{Set, entry};

/// A class: a described instruction, one vector file, or the words the tables don't decode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// The instruction at this index, the core's of `Isa::INSTRUCTIONS` first, then the FPU's ([`crate::tables`]).
    Described(usize),
    /// Words no encoding of the tables matches: UNDEFINSTR, NOCP in the coprocessor space.
    Undefined,
    /// Words of CP10 and CP11 that the FPU doesn't execute, each with CP10 off and on.
    UndefinedFp,
}

impl Class {
    /// Every class of the core: the described instructions in the tables' order, then the undefined words.
    pub(crate) fn all() -> Vec<Self> {
        Self::of(Set::Core)
    }

    /// Every class of `set`, its undefined words last.
    pub(crate) fn of(set: Set) -> Vec<Self> {
        let undefined = match set {
            Set::Core => Self::Undefined,
            Set::Fpu => Self::UndefinedFp,
        };
        let described = set.instructions().map(Self::Described);
        described.chain([undefined]).collect()
    }

    /// The name: the instruction's, or `undefined`.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Described(i) => entry(i).name(),
            Self::Undefined => "undefined",
            Self::UndefinedFp => "undefined-fp",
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
        // #[gamma::skip(collection.reverse_array, reason = "a slug is one class's")]
        let all = [Set::Core, Set::Fpu].map(Self::of);
        all.into_iter().flatten().find(|c| c.slug() == slug)
    }

    /// The names of its encodings: the instruction's, or `T16` and `T32` for the undefined words, of the FPU `DESCRIBED`,
    /// words of an instruction's encoding or its double-precision form, and `OTHER`.
    pub(crate) fn encodings(self) -> Vec<&'static str> {
        match self {
            Self::Described(i) => entry(i).encodings().iter().map(Encoding::name).collect(),
            Self::Undefined => vec!["T16", "T32"],
            Self::UndefinedFp => vec!["DESCRIBED", "OTHER"],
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

/// Whether `insn`, whose verdict at its place is `verdict` ([`Set::verdict_at`]), stands there, as the plan asks (the one
/// predicate, which a row of an UNPREDICTABLE word bypasses): no instruction of another extension the board implements
/// ([`foreign`]), and not UNPREDICTABLE by the translator's verdict at a pc that is a multiple of 4 and that place in an
/// IT block of EQ. An UNDEFINED word stands: it raises UNDEFINSTR. A plan asks the verdict once per word and place.
pub(crate) fn stands_by(insn: Insn, verdict: Verdict) -> bool {
    !foreign(insn) && !matches!(verdict, Verdict::Unpredictable(_))
}

/// Whether `insn`, whose verdict at its place is `verdict` ([`Set::verdict_at`]), is UNPREDICTABLE there, as a plan of
/// UNPREDICTABLE words asks (specs/architecture/isa-vectors.md, "The rows of UNPREDICTABLE words"): no instruction of
/// another extension the board implements ([`foreign`]), and UNPREDICTABLE by the translator's verdict at a pc that is a multiple of 4 and that place in an IT
/// block of EQ.
pub(crate) fn unpredictable_by(insn: Insn, verdict: Verdict) -> bool {
    !foreign(insn) && matches!(verdict, Verdict::Unpredictable(_))
}

/// Whether `insn`, whose verdict outside an IT block is `verdict` ([`Set::verdict_at`]), executes there at a pc that is a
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
    // #[gamma::skip(arith.add_to_sub, reason = "any pc that is no multiple of 4 gives the same")]
    // #[gamma::skip(literal.int_decrement, reason = "any pc that is no multiple of 4 gives the same")]
    // #[gamma::skip(literal.int_increment, reason = "any pc that is no multiple of 4 gives the same")]
    // #[gamma::skip(call.replace_with_default, reason = "ITSTATE outside an IT block is 0")]
    // #[gamma::skip(call_result.default, reason = "ITSTATE outside an IT block is 0")]
    let verdict = Set::Core.verdict(insn, layout::CODE + 2, itstate(Position::Outside));
    matches!(verdict, Verdict::Unpredictable(_))
}

/// The translator's verdict on `insn`, of the core's set, at a pc that is a multiple of 4 and `position`: its UNPREDICTABLE
/// case, if any, and what [`stands_by`], [`unpredictable_by`], and [`executes_by`] read.
#[cfg(test)]
pub(crate) fn verdict_at(insn: Insn, position: Position) -> Verdict {
    Set::Core.verdict_at(insn, position)
}

impl Set {
    /// The translator's verdict on `insn`, of the set, at a pc that is a multiple of 4 and `position`.
    pub(crate) fn verdict_at(self, insn: Insn, position: Position) -> Verdict {
        self.verdict(insn, layout::CODE, itstate(position))
    }

    /// Whether `insn`, whose verdict at its place is `verdict`, stands there as a plan of the set asks: a word of the core's
    /// as [`stands_by`] says; one of the FPU's where it executes, since the class `undefined-fp` has the UNDEFINED ones.
    pub(crate) fn stands(self, insn: Insn, verdict: Verdict) -> bool {
        match self {
            Self::Core => stands_by(insn, verdict),
            Self::Fpu => executes_by(insn, verdict),
        }
    }
}

/// ITSTATE of `position`, in a block of the condition EQ.
const fn itstate(position: Position) -> u8 {
    match position {
        Position::Outside => 0,
        Position::Left(left) => left.mark(),
    }
}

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

/// What the core's tables find for `insn`.
pub(crate) fn found(insn: Insn) -> Option<(usize, usize)> {
    Set::Core.found(insn)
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
    covering(&WIDE, wide_word, free)
}

/// The words `word` makes of the rows of the design of `counts` that `free` takes; for a pair no such row shows, the
/// first of the design's rows that it takes once it has the pair.
fn covering(
    counts: &[usize],
    word: fn(&[usize]) -> Insn,
    free: impl Fn(&Insn) -> bool,
) -> Vec<Insn> {
    let mut shown: BTreeSet<Pair> = BTreeSet::new();
    let rows = design(counts);
    let mut out: Vec<Insn> = Vec::new();
    for row in &rows {
        if free(&word(row)) {
            shown.extend(pairs_of(row));
            out.push(word(row));
        }
    }
    for pair in rows.iter().flat_map(|row| pairs_of(row)) {
        // Taken as shown also where no row can show it, so that its next row doesn't search again.
        if shown.insert(pair)
            && let Some(other) = with(&rows, pair).find(|r| free(&word(r)))
        {
            shown.extend(pairs_of(&other));
            out.push(word(&other));
        }
    }
    out
}

/// The double-precision forms of the data-processing instructions that no word of the covering is, a word each, in the
/// order of the encodings.
#[rustfmt::skip]
const DOUBLES: [u32; 42] = [
    // VMLS, VNMUL, and VFMS.
    0xEE00_0B40, 0xEE20_0B40, 0xEEA0_0B40,
    // VMOV (register), VABS, VNEG, and VSQRT; VCVTB and VCVTT from half precision and to it.
    0xEEB0_0B40, 0xEEB0_0BC0, 0xEEB1_0B40, 0xEEB1_0BC0, 0xEEB2_0B40, 0xEEB2_0BC0, 0xEEB3_0B40, 0xEEB3_0BC0,
    // VCMP; VCMP and VCMPE with zero; VRINTR, VRINTZ, and VRINTX.
    0xEEB4_0B40, 0xEEB5_0B40, 0xEEB5_0BC0, 0xEEB6_0B40, 0xEEB6_0BC0, 0xEEB7_0B40,
    // VCVT from an integer, and from fixed point of 16 and 32 bits.
    0xEEB8_0B40, 0xEEB8_0BC0, 0xEEBA_0B40, 0xEEBA_0BC0, 0xEEBB_0B40,
    // VCVTR and VCVT to an integer, unsigned and signed, and to fixed point.
    0xEEBC_0B40, 0xEEBC_0BC0, 0xEEBD_0B40, 0xEEBD_0BC0, 0xEEBE_0B40, 0xEEBE_0BC0, 0xEEBF_0B40, 0xEEBF_0BC0,
    // VMAXNM; VRINTA, VRINTN, VRINTP, and VRINTM; VCVTA, VCVTN, VCVTP, and VCVTM, unsigned and signed.
    0xFE80_0B00, 0xFEB8_0B40, 0xFEB9_0B40, 0xFEBA_0B40, 0xFEBB_0B40, 0xFEBC_0B40, 0xFEBC_0BC0, 0xFEBD_0BC0,
    0xFEBE_0B40, 0xFEBE_0BC0, 0xFEBF_0B40, 0xFEBF_0BC0,
];

/// The words of CP10 and CP11 that the FPU doesn't execute, UNDEFINED by the translator's verdict: those of an
/// instruction's encoding or its double-precision form (`described`), whose decode may check CP10, else the others. The
/// words of the spike on the board first (specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab, "The words"),
/// then a covering of the free fields ([`covering`]), and behind it, so that no row before moves, the [`DOUBLES`].
pub(crate) fn undefined_fp(described: bool) -> Vec<Insn> {
    // VADD.F64, VCVT.F64.F32, and VMOV of D16; VLLDM, VLSTM, VDIV with op 1, a word beside VMAXNM's, and one of LDC2.
    let first: &[u32] = if described {
        &[0xEE30_0B00, 0xEEB7_0AC0, 0xEC43_2B30]
    } else {
        &[
            0xEC30_0A00,
            0xEC20_0A00,
            0xEE80_0A40,
            0xFEB0_0A40,
            0xFC10_0A00,
        ]
    };
    let single = |insn: &Insn| Insn::from_word(insn.word() & !(1 << 8), true);
    let of_an_encoding = |insn: &Insn| Set::Fpu.found(single(insn)).is_some();
    let free = |insn: &Insn| {
        let verdict = Set::Fpu.verdict_at(*insn, Position::Outside);
        verdict == Verdict::Undefined && of_an_encoding(insn) == described
    };
    let mut out: Vec<Insn> = first.iter().map(|&w| Insn::from_word(w, true)).collect();
    out.extend(covering(&FP_WIDE, fp_word, free));
    if described {
        out.extend(DOUBLES.map(|w| Insn::from_word(w, true)));
    }
    out
}

/// The values of the free fields of a word of CP10 or CP11: the first halfword's bits 12 and 9:8, 6 values (`111x1111` is
/// no coprocessor space), and its two low nibbles; the second's highest nibble, bit 8, and its two low nibbles. Of the
/// highest and the lowest nibble, a register's or a list's alone, four values, a multiple of 5 each.
const FP_WIDE: [usize; 7] = [6, 16, 16, 4, 2, 16, 4];

/// The word of the values of [`FP_WIDE`].
fn fp_word(row: &[usize]) -> Insn {
    // Bits 25:24 of the word 00, 01, or 10, and bit 28.
    let kind = row[0] % 3 + 16 * (row[0] / 3);
    let values = [kind, row[1], row[2], 5 * row[3], row[4], row[5], 5 * row[6]];
    let fields = values.into_iter().zip([24, 20, 16, 12, 8, 4, 0]);
    // #[gamma::skip(literal.int_increment, reason = "each value fits a word")]
    let bits = |v: usize| u32::try_from(v).unwrap_or(0);
    let word = fields.fold(0xEC00_0A00, |w, (v, at)| w + (bits(v) << at));
    Insn::from_word(word, true)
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
