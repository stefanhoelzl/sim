//! The plan's columns of an FPU's encoding, and the FP state of its rows: the values of the S registers an instruction
//! reads, a list for each kind of operand; FPSCR's modes, crossed with them; whether an FP context is active; and CP10's
//! access, on, on for privileged code alone, or off, which leaves the word without its effect.
//!
//! ```text
//!  FPCA 1:  FPSCR the row's modes and flags     FPDSCR other modes, which a context made by mistake shows
//!  FPCA 0:  FPDSCR the row's modes              FPSCR other modes and flags, which the new context replaces
//! ```
//!
//! The condition flags are a function of the row's number, and the cumulative bits 0 but in every eighth row, so that a
//! bit an instruction sets shows in most and one it clears by mistake in some.

use sim_arch_armv8m::facts::{Facts, State as Reads};
use sim_arch_armv8m::fields::FieldKind;

use super::typed::{Bits, Fields};
use super::values::{EDGES, Listed, patterns, preserved};
use super::{Column, Plan, Prepared, Row};
use crate::cases::{Left, Position};
use crate::format::{FP_DEFAULT, FPDSCR_BITS, FPSCR_BITS, Fp};
use crate::tables::Set;

/// The operand lists of the fields `Vd`, `Vn`, and `Vm`.
pub(crate) type Singles = [&'static [Listed]; 3];

/// A list's entry.
const fn v(value: u32, fault: &'static str) -> Listed {
    Listed { value, fault }
}

/// The values of a number an instruction calculates with, its quiet NaN `quiet` and its signaling one `signaling`, those
/// of its operand alone, so that the one that a result takes shows. The first five are the edges of the triples: two
/// that a sum or a product rounds, an overflow, and an underflow.
const fn numbers(quiet: u32, signaling: u32) -> [Listed; 16] {
    [
        v(0x3F80_0000, "1"),
        v(0x3380_0000, "half the last bit of 1: a tie"),
        v(
            0xBF80_0001,
            "the neighbor of 1, negative: an inexact product",
        ),
        v(0x7F7F_FFFF, "the greatest normal number: an overflow"),
        v(0x0080_0000, "the least normal number: an underflow"),
        v(0, "0"),
        v(0x8000_0000, "-0"),
        v(0x0000_0001, "the least subnormal number"),
        v(0x807F_FFFF, "the greatest subnormal number, negative"),
        v(0x3F00_0000, "a half: a product that becomes subnormal"),
        v(0xC020_0000, "-2.5: a tie of a rounding to an integer"),
        v(0x4F00_0000, "2^31: past the largest signed integer"),
        v(0x7F80_0000, "infinity"),
        v(0xFF80_0000, "-infinity"),
        v(quiet, "a quiet NaN of the operand's own"),
        v(signaling, "a signaling NaN of the operand's own"),
    ]
}

/// The numbers of the operands `Vd`, `Vn`, and `Vm`.
pub(crate) const NUMBERS: Singles = [
    &numbers(0x7FC1_2345, 0xFF81_2345),
    &numbers(0xFFD2_3459, 0x7F92_3459),
    &numbers(0x7FE3_458D, 0xFFA3_458D),
];

/// The numbers rounded to an integer: ties and the borders of the integers of 32 bits.
const TO_INTEGER: &[Listed; 16] = &[
    v(0x3F00_0000, "0.5: a tie to 0 or 1"),
    v(0x3FC0_0000, "1.5: a tie to 1 or 2"),
    v(0xC020_0000, "-2.5: a tie to -2 or -3"),
    v(0xBF00_0001, "below -0.5: no tie"),
    v(0x4B00_0001, "2^23 + 1: an integer already"),
    v(0x4EFF_FFFF, "the largest number below 2^31"),
    v(0x4F00_0000, "2^31: past the largest signed integer"),
    v(0xCF00_0000, "-2^31: the smallest signed integer"),
    v(0xCF00_0001, "past the smallest signed integer"),
    v(0x4F7F_FFFF, "the largest number below 2^32"),
    v(0x4F80_0000, "2^32: past the largest unsigned integer"),
    v(0x8000_0000, "-0"),
    v(0x0000_0001, "a subnormal number"),
    v(0xFF80_0000, "-infinity"),
    v(0x7FE3_458D, "a quiet NaN"),
    v(0xFFA3_458D, "a signaling NaN"),
];
pub(crate) const TO_INTEGERS: Singles = [TO_INTEGER; 3];

/// The integers that become a number: those of 24 bits and more, whose rounding shows.
const INTEGER: &[Listed; 16] = &[
    v(0, "0"),
    v(1, "1"),
    v(0xFFFF_FFFF, "-1, or the largest unsigned: rounded to 2^32"),
    v(0x7FFF_FFFF, "the largest signed: rounded to 2^31"),
    v(0x8000_0000, "the smallest signed, or 2^31"),
    v(0x8000_0001, "the last bit lost"),
    v(0x00FF_FFFF, "the largest of 24 bits: exact"),
    v(0x0100_0001, "2^24 + 1: a tie to the even one below"),
    v(0x0100_0003, "2^24 + 3: a tie to the even one above"),
    v(0xFEFF_FFFF, "-(2^24 + 1): a tie, negative"),
    v(0x01FF_FFFF, "a tie that carries into the exponent"),
    v(0x7FFF_FFBF, "just below a tie"),
    v(0x7FFF_FFC1, "just above a tie"),
    v(0xFFFF_FF7F, "just below an unsigned tie"),
    v(0x1234_5678, "every byte another"),
    v(0xEDCB_A987, "the same, negative"),
];
pub(crate) const INTEGERS: Singles = [INTEGER; 3];

/// The values of VCVT with fixed point, whose one register holds a number or an integer of 32 or 16 bits.
const FIXED: &[Listed; 16] = &[
    v(0x0000_7FFF, "the largest signed halfword"),
    v(0x8000_8000, "the smallest signed word and halfword nearly"),
    v(0xFFFF_FFFF, "-1, or the largest unsigned"),
    v(
        0x1234_ABCD,
        "a negative low halfword below a positive high one",
    ),
    v(0x0100_0001, "2^24 + 1: a tie to the even one below"),
    v(0x01FF_FFFF, "a tie that carries into the exponent"),
    v(0, "0"),
    v(0x3F00_0000, "0.5"),
    v(0xBFC0_0001, "about -1.5: an inexact one"),
    v(0x46FF_FE00, "32767: the largest signed halfword"),
    v(0x4780_0000, "65536: past the largest unsigned halfword"),
    v(0xC700_0100, "-32769: past the smallest signed halfword"),
    v(0x4EFF_FFFF, "the largest number below 2^31"),
    v(0xFF80_0000, "-infinity"),
    v(0x0000_0001, "a subnormal number"),
    v(0xFFA3_458D, "a signaling NaN"),
];
pub(crate) const FIXED_POINT: Singles = [FIXED; 3];

/// The values of VCVTB and VCVTT: numbers at the borders of half precision, then two halves each, the low one first.
const HALF: &[Listed; 16] = &[
    v(0x3F80_1000, "1 and half the last bit of a half: a tie"),
    v(0x3F80_3001, "above a tie"),
    v(0xC77F_E000, "-65504: the greatest half"),
    v(0x477F_F000, "65520: a tie to 65536, past the greatest half"),
    v(
        0x387F_F000,
        "just below the least normal half: a subnormal one",
    ),
    v(
        0xB300_0000,
        "half the least subnormal half, negative: a tie to 0",
    ),
    v(0x8000_0001, "a subnormal number, far below any half"),
    v(0x7FE3_458D, "a quiet NaN"),
    v(0xFFA3_458D, "a signaling NaN"),
    v(0x7F80_0000, "infinity"),
    v(0x7E12_7C01, "a signaling NaN, and a quiet one"),
    v(0xFC00_7C00, "infinity, and -infinity"),
    v(
        0x8001_03FF,
        "the greatest subnormal half, and the least, negative",
    ),
    v(0x7BFF_8000, "-0, and the greatest"),
    v(0x0400_3555, "a third, and the least normal"),
    v(0xFFFF_FD23, "a signaling NaN, and a quiet one, negative"),
];
pub(crate) const HALVES: Singles = [HALF; 3];

/// FPSCR's AHP, DN, FZ, and the lowest bit of `RMode` [DDI0553 rB.z §D1.2.103].
const AHP: u32 = 1 << 26;
const DN: u32 = 1 << 25;
const FZ: u32 = 1 << 24;
const RMODE: u32 = 22;

/// The levels of [`Column::FpMode`]: `RMode` with FZ and DN, the first [`ROUNDINGS`] `RMode` alone, and AHP the parity of
/// the four bits, so that every two of the five bits take all four pairs.
pub(crate) const MODES: usize = 16;
/// The levels of `RMode` alone.
pub(crate) const ROUNDINGS: usize = 4;

/// FPSCR's modes of the level `l`.
fn mode(l: usize) -> u32 {
    let bit = |k: usize, at: u32| if l >> k & 1 == 1 { at } else { 0 };
    let parity = if l.count_ones() % 2 == 1 { AHP } else { 0 };
    bit(0, 1 << RMODE) | bit(1, 2 << RMODE) | bit(2, FZ) | bit(3, DN) | parity
}

/// The levels of [`Column::Fpscr`], of VMRS: no bit, the four patterns of the 15 bits, in which each has its own column of
/// values, their complements, and every bit.
pub(crate) const FPSCRS: usize = 10;

/// FPSCR of the level `l`.
fn whole(l: usize) -> u32 {
    let bits = Bits::new(FPSCR_BITS);
    // #[gamma::skip(literal.int_increment, reason = "there are four patterns")]
    let pattern = |k: usize| patterns(bits.len()).nth(k).unwrap_or(0);
    let value = match l {
        0 => 0,
        1..=4 => pattern(l - 1),
        5..=8 => !pattern(l - 5),
        _ => u32::MAX,
    };
    bits.deposit(value)
}

/// The levels of [`Column::Cp10`]: CPACR's value of each, on, on for privileged code alone, and off.
pub(crate) const ACCESSES: [u32; 3] = [3, 1, 0];
/// The level of CP10 on for privileged code alone.
const PRIVILEGED: usize = 1;

/// The levels of [`Column::Fpca`]: a context active, then none.
pub(crate) const CONTEXTS: usize = 2;

/// The bits of FPSCR of which the row's number gives each its own column of values ([`preserved`]), with the columns that
/// the core's state leaves free: N, Z, C, V, then the cumulative ones.
const FLAGS: [(u32, usize); 4] = [(31, 5), (30, 15), (29, 16), (28, 17)];
const CUMULATIVE: [(u32, usize); 6] = [(0, 19), (1, 23), (2, 25), (3, 27), (4, 28), (7, 30)];

/// A row of a word that the plan's own rows don't show, of the spike on the board
/// (specs/planned/floating-point/spikes/fp-vectors.md at c819a1fab, "The words").
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fixed {
    /// Its name.
    pub(crate) name: &'static str,
    pub(crate) word: u32,
    /// S registers with their values.
    pub(crate) singles: &'static [(usize, u32)],
    /// FPSCR's modes.
    pub(crate) modes: u32,
    pub(crate) cp10: u32,
    pub(crate) fpca: u32,
    /// Whether it is last in an IT block, which executes it or not.
    pub(crate) executes: Option<bool>,
}

impl Fixed {
    /// The row `name` of `word`, CP10 on and a context active, outside an IT block.
    pub(crate) const fn new(name: &'static str, word: u32) -> Self {
        Self {
            name,
            word,
            singles: &[],
            modes: 0,
            cp10: 3,
            fpca: 1,
            executes: None,
        }
    }

    pub(crate) const fn singles(self, singles: &'static [(usize, u32)]) -> Self {
        Self { singles, ..self }
    }

    /// With FZ 1.
    pub(crate) const fn flushing(self) -> Self {
        Self { modes: FZ, ..self }
    }

    /// With CP10 off.
    pub(crate) const fn off(self) -> Self {
        Self { cp10: 0, ..self }
    }

    /// Without an active context.
    pub(crate) const fn new_context(self) -> Self {
        Self { fpca: 0, ..self }
    }

    /// Last in an IT block, executed or not.
    pub(crate) const fn in_it(self, executes: bool) -> Self {
        Self {
            executes: Some(executes),
            ..self
        }
    }
}

impl Plan {
    /// Whether its encoding is the FPU's.
    pub(super) fn is_fp(&self) -> bool {
        self.set == Set::Fpu
    }

    /// The list of the S register field `name`.
    pub(super) fn singles_of(&self, name: &str) -> Option<&'static [Listed]> {
        let at = ["Vd", "Vn", "Vm"].iter().position(|&n| n == name)?;
        // #[gamma::skip(logical.and_remove_left, reason = "an encoding whose fields name S registers has no other field of the FPU")]
        let single = |f: &&super::Field| f.name == name && matches!(f.kind, FieldKind::Single(_));
        self.fields.iter().find(single)?;
        Some(self.hint.singles[at])
    }

    /// The columns of the S registers it reads: the fields that name one some word reads by that field alone.
    pub(super) fn single_columns(&self) -> Vec<(Column, usize)> {
        let named = self.fields.iter().filter(|f| f.is_fp());
        let read = |name: &str| {
            self.combos.iter().any(|c| {
                let f = self.fields_of(c.word);
                // #[gamma::skip(logical.and_remove_left, reason = "among the combinations is one whose every other field differs too")]
                let same = self.fields.iter().filter(|o| o.is_fp() && o.name != name);
                let alone = same.into_iter().all(|o| f.get(o.name) != f.get(name));
                alone
                    && self
                        .facts(f)
                        .is_some_and(|facts| reads(&facts, f.get(name)))
            })
        };
        let columns = named.filter_map(|f| Some((f.name, self.singles_of(f.name)?)));
        columns
            .filter(|(name, _)| read(name))
            .map(|(name, list)| (Column::Single(name), list.len()))
            .collect()
    }

    /// The columns of the FP state, of an encoding of the FPU: FPSCR whole where a word reads its cumulative bits, else
    /// its modes where one reads some; the context; and CP10's access.
    pub(super) fn fp_columns(&self) -> Vec<(Column, usize)> {
        if !self.is_fp() {
            return Vec::new();
        }
        let reads = self.summary.fp;
        let status = if reads.contains(Reads::CUMULATIVE) {
            Some((Column::Fpscr, FPSCRS))
        } else {
            reads_a_mode(reads).then_some((Column::FpMode, MODES))
        };
        let rest = [(Column::Fpca, CONTEXTS), (Column::Cp10, ACCESSES.len())];
        status.into_iter().chain(rest).collect()
    }

    /// Whether the column `c` of the S register field `name` shows its levels in the word of `f` with `facts`: where the
    /// word reads the register and no earlier column has it.
    pub(super) fn holds_single(
        &self,
        c: usize,
        name: &str,
        f: Fields,
        facts: Option<&Facts>,
    ) -> bool {
        let mut earlier = self.columns[..c].iter();
        let taken = |e: &Column| matches!(*e, Column::Single(e) if f.get(e) == f.get(name));
        facts.is_some_and(|facts| reads(facts, f.get(name))) && !earlier.any(taken)
    }

    /// Whether the level `l` of [`Column::Cp10`] refuses the word of a row of `levels`: off, or on for privileged code
    /// alone and the row unprivileged.
    pub(super) fn refuses(&self, levels: &[usize], l: usize) -> bool {
        let unprivileged = self
            .columns
            .iter()
            .position(|&c| c == Column::Unprivileged)
            .is_some_and(|c| levels[c] == 1);
        ACCESSES[l] == 0 || l == PRIVILEGED && unprivileged
    }

    /// The FP state of `row`'s case, of an encoding of the FPU.
    pub(super) fn fp_state(&self, row: &Row) -> Option<Fp> {
        if !self.is_fp() {
            return None;
        }
        let modes = self.level(row, Column::FpMode);
        // Where no word reads them, others from row to row.
        let modes = mode(modes.unwrap_or(row.number.wrapping_mul(7) % MODES));
        let status = self.level(row, Column::Fpscr).map(whole);
        let status = status.unwrap_or_else(|| modes | status_of(row.number));
        // #[gamma::skip(literal.int_increment, reason = "every plan of the FPU has the column")]
        let accesses = self.level(row, Column::Cp10).unwrap_or(0);
        let active = self.level(row, Column::Fpca) == Some(0);
        let mut fp = fp_state_of(status, active);
        fp.cp10 = ACCESSES[accesses];
        let f = self.fields_of(row.word.word());
        // The first column of a register wins: the later ones come first here.
        for (column, &l) in self.columns.iter().zip(&row.levels).rev() {
            if let Column::Single(name) = *column {
                let list = self.singles_of(name).unwrap_or_default();
                // #[gamma::skip(literal.int_increment, reason = "the column's levels are those of the list")]
                let value = list.get(l).map_or(0, |v| v.value);
                fp.s[(f.get(name) & 31) as usize] = value;
            }
        }
        Some(fp)
    }

    /// The rows of the hint's fixed words, numbered from `from`, each with its case.
    pub(crate) fn fixed_rows(&self, from: usize) -> Vec<(Row, Prepared)> {
        let fixed = self.hint.fixed.iter().enumerate();
        fixed
            .map(|(k, x)| {
                let row = Row {
                    name: x.name.into(),
                    number: from + k,
                    word: self.insn(x.word),
                    levels: vec![0; self.counts.len()],
                    classes: Vec::new(),
                    position: x
                        .executes
                        .map_or(Position::Outside, |_| Position::Left(Left::One)),
                    // #[gamma::skip(fallback.unwrap_or_to_default, reason = "nothing reads it outside an IT block")]
                    // #[gamma::skip(literal.bool_flip, reason = "nothing reads it outside an IT block")]
                    executes: x.executes.unwrap_or(true),
                    offset: 0,
                    xpsr: None,
                };
                let mut prepared = self.prepare(&row);
                let mut fp = fp_state_of(x.modes | status_of(row.number), x.fpca == 1);
                fp.cp10 = x.cp10;
                x.singles.iter().for_each(|&(n, v)| fp.s[n] = v);
                prepared.case.state.fp = Some(fp);
                (row, prepared)
            })
            .collect()
    }
}

/// Whether a word of `facts` reads the S register `n`.
const fn reads(facts: &Facts, n: u32) -> bool {
    facts.singles >> (n & 31) & 1 == 1
}

/// Whether `reads` has one of FPSCR's modes.
pub(super) fn reads_a_mode(reads: Reads) -> bool {
    // #[gamma::skip(collection.reverse_array, reason = "a set")]
    let modes = [Reads::RMODE, Reads::FZ, Reads::DN, Reads::AHP];
    modes.into_iter().any(|m| reads.contains(m))
}

/// The FP state in which an instruction finds the FPSCR `status`: of the context where it is `active`, FPDSCR with other
/// modes; else in FPDSCR, from which the new context takes it, the flags and the cumulative bits 0, and FPSCR with other
/// modes.
fn fp_state_of(status: u32, active: bool) -> Fp {
    let other = status ^ FPDSCR_BITS;
    let (fpscr, default) = if active {
        (status, other)
    } else {
        (other, status)
    };
    Fp {
        fpscr,
        fpdscr: default & FPDSCR_BITS,
        fpca: active.into(),
        ..FP_DEFAULT
    }
}

/// FPSCR's condition flags of the row `number`, and in every eighth row its cumulative bits.
fn status_of(number: usize) -> u32 {
    let bits = |all: &[(u32, usize)]| {
        let set = all.iter().filter(|&&(_, k)| preserved(number, k));
        set.fold(0, |w, &(bit, _)| w | 1 << bit)
    };
    let cumulative = if number % 8 == 7 {
        bits(&CUMULATIVE)
    } else {
        0
    };
    bits(&FLAGS) | cumulative
}

/// The FP state of the undefined word `number`: CP10 on if `on`, else off, its rest of the number.
pub(crate) fn undefined_state(number: usize, on: bool) -> Fp {
    let modes = mode(number % MODES);
    let mut fp = fp_state_of(modes | status_of(number), number % 4 < 2);
    fp.cp10 = if on { 3 } else { 0 };
    fp
}

/// The number of a list's first values that the triples take, the edges.
pub(super) const FP_EDGES: usize = EDGES.len();

#[cfg(test)]
mod tests;
