//! The test values of the Armv8-M field types (specs/planned/hw-oracle/typed-fields.md), the levels of the plan's
//! field columns: each type defines its values in its own implementation, so the ISA crate holds no test knowledge. A
//! type whose values are its own (`FirstCond`, `SysM`, `MsrMask`, `Hint`, `Op<N>`, `Rotate`, `RegShiftType`) lists none:
//! its values are those the decode tables accept, enumerated.
//!
//! An encoding's fields ([`fields`]) are the decoder's, but its should-be fields, each with the letter of the rule's
//! pattern of the same bits, its type's kind, and its test values.

use sim::desc::__private::{Encoding, EncodingField};
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::fields::{
    BarrierOption, Base, BranchOffset, Cond, Dst, DstPc, FieldKind, FirstCond, Flag, Hint, Imm,
    Index, ItMask, ModImm, MsrMask, Op, Opaque, RegList, RegShiftType, Rotate, SBit, ShiftAmount,
    ShiftType, Src, SrcDst, SrcDstPc, SysM, Target, WbBase,
};

use super::values::patterns;
use crate::format::Insn;
use crate::rules::{Bits, Rule};

/// A field of an encoding: the column whose values its type gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldAt {
    /// The indices of the instruction in the tables and of the encoding in its entry.
    at: (usize, usize),
    encoding: &'static Encoding<Armv8m>,
    field: usize,
}

/// A level of a column: a value, and a shift type's amount (0 for the others).
pub(crate) type Level = (u32, u32);

/// The most bits an enumeration of an encoding's words varies.
const ENUMERATED: u32 = 15;

impl FieldAt {
    /// The field `field`, its index in [`Encoding::fields`], of the encoding `e` of the instruction `i` of the tables.
    pub(crate) fn new((i, e): (usize, usize), field: usize) -> Self {
        let encoding = &TABLES.instructions()[i].encodings()[e];
        Self {
            at: (i, e),
            encoding,
            field,
        }
    }

    /// The field.
    fn field(&self) -> &'static EncodingField<Armv8m> {
        &self.encoding.fields()[self.field]
    }

    /// The field's width.
    fn width(&self) -> u32 {
        width(self.field())
    }

    /// All ones of the field's width.
    fn ones(&self) -> u32 {
        u32::MAX >> (32 - self.width())
    }

    /// The values the decode tables accept, ascending: those of the words of the encoding, its should-be fields at
    /// their values and every other field at each of its values, that the tables give the encoding and that decode.
    fn accepted(&self) -> Vec<Level> {
        let fields = self.encoding.fields();
        let varied: Vec<&EncodingField<Armv8m>> = fields
            .iter()
            .filter(|f| !matches!(f.kind(), FieldKind::ShouldBe(_)))
            .collect();
        let bits: u32 = varied.iter().map(|f| width(f)).sum();
        // invariant-not-enforced: own-values-enumerated An encoding of a field of values of its own varies at most
        // ENUMERATED bits.
        assert!(bits <= ENUMERATED, "{bits} bits to enumerate");
        let should_be =
            fields
                .iter()
                .fold(self.encoding.pattern().value(), |w, f| match f.kind() {
                    FieldKind::ShouldBe(v) => w | deposit(f, v),
                    _ => w,
                });
        let mut values: Vec<u32> = (0..1u32 << bits)
            .map(|n| word(should_be, &varied, n))
            .filter(|&w| self.is_this(w) && self.encoding.decode(w).is_ok())
            .map(|w| extract(self.field(), w))
            .collect();
        values.sort_unstable();
        values.dedup();
        values.into_iter().map(plain).collect()
    }

    /// Whether the tables give `word` this encoding.
    fn is_this(&self, word: u32) -> bool {
        let found = match Insn::from_word(word, self.encoding.pattern().bits() == 32) {
            Insn::Narrow(hw) => TABLES.find16(hw),
            Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
        };
        found == Some(self.at)
    }

    /// Each register of the field's width, a level of its own.
    fn registers(&self) -> Vec<Level> {
        (0..=self.ones()).map(plain).collect()
    }

    /// An immediate's values: 0, all ones, the lowest bit, the highest, then the [`patterns`] in which each bit has
    /// its own column of values, so that two bits exchanged, or one dropped, change one; of one bit, 0 and 1.
    fn immediates(&self) -> Vec<Level> {
        let top = 1 << (self.width() - 1);
        let values = [0, self.ones(), 1, top].into_iter();
        distinct(values.chain(patterns(self.width() as usize)).map(plain))
    }
}

/// The width of `field`: the sum of its parts'.
fn width(field: &EncodingField<Armv8m>) -> u32 {
    field.parts().iter().map(|&(_, width)| width).sum()
}

/// The bits of `field` in a word.
pub(crate) fn bits(field: &EncodingField<Armv8m>) -> Bits {
    let parts = field.parts().iter();
    Bits::new(parts.fold(0, |mask, &(lowest, width)| {
        mask | (u32::MAX >> (32 - width)) << lowest
    }))
}

/// The word `base` with the fields `varied` at the values of `n`'s bits, the first field's the highest.
fn word(base: u32, varied: &[&EncodingField<Armv8m>], n: u32) -> u32 {
    let mut below = varied.iter().map(|f| width(f)).sum::<u32>();
    varied.iter().fold(base, |w, f| {
        below -= width(f);
        w | deposit(f, n >> below & (u32::MAX >> (32 - width(f))))
    })
}

/// The bits of `field`'s value `v` in a word: its parts, the first the highest bits of `v`.
fn deposit(field: &EncodingField<Armv8m>, v: u32) -> u32 {
    let mut below = width(field);
    field.parts().iter().fold(0, |w, &(lowest, width)| {
        below -= width;
        w | (v >> below & (u32::MAX >> (32 - width))) << lowest
    })
}

/// The value of `field` in `word`: its parts' bits joined, the first highest.
fn extract(field: &EncodingField<Armv8m>, word: u32) -> u32 {
    field.parts().iter().fold(0, |v, &(lowest, width)| {
        v << width | word >> lowest & (u32::MAX >> (32 - width))
    })
}

/// A field's value without an amount.
const fn plain(v: u32) -> Level {
    (v, 0)
}

/// The levels of `levels`, each where it first stands.
fn distinct(levels: impl Iterator<Item = Level>) -> Vec<Level> {
    let mut out: Vec<Level> = Vec::new();
    for level in levels {
        if !out.contains(&level) {
            out.push(level);
        }
    }
    out
}

/// The values of a field type's column, the levels of the plan.
pub(crate) trait TestValues {
    /// The levels of `column`, a field of this type.
    fn values(column: &FieldAt) -> Vec<Level>;
}

/// The register types: each register a level of its own.
impl<const N: u32> TestValues for Src<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl<const N: u32> TestValues for Dst<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl<const N: u32> TestValues for SrcDst<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl<const N: u32> TestValues for Base<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl<const N: u32> TestValues for WbBase<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl<const N: u32> TestValues for Index<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl TestValues for DstPc {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl TestValues for SrcDstPc {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

impl TestValues for Target {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.registers()
    }
}

/// A branch's condition: each of 0 to 13, 14 and 15 being other encodings.
impl TestValues for Cond {
    fn values(_: &FieldAt) -> Vec<Level> {
        (0..14).map(plain).collect()
    }
}

/// IT's mask: each, of a block of 1 to 4 instructions.
impl TestValues for ItMask {
    fn values(column: &FieldAt) -> Vec<Level> {
        (1..=column.ones()).map(plain).collect()
    }
}

/// The modified immediates `i:imm3:imm8`: a byte alone, in the low, the high, and every halfword's byte, then rotated
/// by 8, 9, 14, 21, 24, and 31, in which each bit of a rotation has its own column of values.
impl TestValues for ModImm {
    fn values(_: &FieldAt) -> Vec<Level> {
        const MODIFIED: [u32; 16] = [
            0x001, 0x0FF, 0x080, 0x055, 0x180, 0x155, 0x280, 0x255, 0x380, 0x355, 0x400, 0x4FF,
            0x72A, 0xAFF, 0xC55, 0xF80,
        ];
        MODIFIED.map(plain).to_vec()
    }
}

/// A shift type with its amount, the encoding's [`ShiftAmount`]: LSL, LSR, and ASR of 0, 1, 31, and one of the
/// patterns 21, 6, and 24 of an amount's 5 bits, which every type decodes alike; RRX and ROR of 1, 31, and 21.
impl TestValues for ShiftType {
    fn values(_: &FieldAt) -> Vec<Level> {
        let types = [(0, 21), (1, 6), (2, 24), (3, 21)].into_iter();
        let all = types.flat_map(|(y, pattern)| [0, 1, 31, pattern].map(|amount| (y, amount)));
        distinct(all)
    }
}

/// The amount of a shift, which the shift type's levels hold: one level.
impl TestValues for ShiftAmount {
    fn values(_: &FieldAt) -> Vec<Level> {
        vec![plain(0)]
    }
}

/// A register list: all registers, the lowest alone, the highest alone, the [`patterns`], and their complements (a
/// list with gaps, its order, its count).
impl<const N: u32> TestValues for RegList<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        let (ones, width) = (column.ones(), column.width() as usize);
        let values = [ones, 1, 1 << (width - 1)].into_iter();
        let values = values
            .chain(patterns(width))
            .chain(patterns(width).map(|p| ones & !p));
        distinct(values.map(plain))
    }
}

/// The immediates, and the bits whose values are no class of their own: a branch offset, a flag, the S bit, a
/// barrier's option (which the decode functions take alike), the coprocessor bits.
impl<const N: u32> TestValues for Imm<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

impl<const N: u32> TestValues for BranchOffset<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

impl TestValues for Flag {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

impl TestValues for SBit {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

impl TestValues for BarrierOption {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

impl<const N: u32> TestValues for Opaque<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

/// The types of values of their own: those the decode tables accept.
impl TestValues for FirstCond {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for SysM {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for MsrMask {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for Hint {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl<const N: u32> TestValues for Op<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for Rotate {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for RegShiftType {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.accepted()
    }
}

/// The values of `column`'s type, by its kind; `None` of should-be bits, which have no values, but their value. A
/// type of several widths has one implementation: its values read the column's width.
pub(crate) fn values(column: &FieldAt) -> Option<Vec<Level>> {
    let values = match column.field().kind() {
        FieldKind::Src => Src::<4>::values,
        FieldKind::Dst => Dst::<4>::values,
        FieldKind::SrcDst => SrcDst::<4>::values,
        FieldKind::Base => Base::<4>::values,
        FieldKind::WbBase => WbBase::<4>::values,
        FieldKind::Index => Index::<4>::values,
        FieldKind::DstPc => DstPc::values,
        FieldKind::SrcDstPc => SrcDstPc::values,
        FieldKind::Target => Target::values,
        FieldKind::Cond => Cond::values,
        FieldKind::FirstCond => FirstCond::values,
        FieldKind::ItMask => ItMask::values,
        FieldKind::ModImm => ModImm::values,
        FieldKind::ShiftType => ShiftType::values,
        FieldKind::ShiftAmount => ShiftAmount::values,
        FieldKind::RegShiftType => RegShiftType::values,
        FieldKind::Rotate => Rotate::values,
        FieldKind::RegList => RegList::<13>::values,
        FieldKind::BranchOffset => BranchOffset::<11>::values,
        FieldKind::Imm => Imm::<12>::values,
        FieldKind::Flag => Flag::values,
        FieldKind::SBit => SBit::values,
        FieldKind::SysM => SysM::values,
        FieldKind::MsrMask => MsrMask::values,
        FieldKind::BarrierOption => BarrierOption::values,
        FieldKind::Hint => Hint::values,
        FieldKind::Op => Op::<4>::values,
        FieldKind::Opaque => Opaque::<16>::values,
        FieldKind::ShouldBe(_) => return None,
    };
    Some(values(column))
}

/// A field of an encoding as the plan sees it: the decoder's, but a should-be one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    /// The letter of the rule's pattern of the same bits, its column's name.
    pub(crate) letter: char,
    /// Its type's kind.
    pub(crate) kind: FieldKind,
    /// Its bits in the word.
    pub(crate) bits: Bits,
    /// Its type's test values ([`TestValues`]).
    pub(crate) levels: Vec<Level>,
}

impl Field {
    /// Whether it names a register.
    pub(crate) const fn is_register(&self) -> bool {
        matches!(
            self.kind,
            FieldKind::Src
                | FieldKind::Dst
                | FieldKind::SrcDst
                | FieldKind::Base
                | FieldKind::WbBase
                | FieldKind::Index
                | FieldKind::DstPc
                | FieldKind::SrcDstPc
                | FieldKind::Target
        )
    }

    /// Whether it is a register whose value the instruction reads, a value column's: a source, of an address but a
    /// base, an index, or a target.
    pub(crate) const fn is_read(&self) -> bool {
        matches!(
            self.kind,
            FieldKind::Src | FieldKind::SrcDst | FieldKind::SrcDstPc
        )
    }

    /// Whether it is a reserved hint's number, whose value is one class rotating over the rows.
    pub(crate) const fn is_number(&self) -> bool {
        matches!(self.kind, FieldKind::Hint)
    }

    /// Whether it is a shift's type, whose levels hold the amount.
    pub(crate) const fn is_shift(&self) -> bool {
        matches!(self.kind, FieldKind::ShiftType)
    }

    /// Whether it is a shift's amount, which the type's levels set.
    pub(crate) const fn is_amount(&self) -> bool {
        matches!(self.kind, FieldKind::ShiftAmount)
    }

    /// Whether it is a branch's condition.
    pub(crate) const fn is_condition(&self) -> bool {
        matches!(self.kind, FieldKind::Cond)
    }

    /// Whether it chooses the operation: a shift's type, a type of values of its own but a hint's number, or one bit.
    pub(crate) fn is_operation(&self) -> bool {
        let own = matches!(
            self.kind,
            FieldKind::FirstCond
                | FieldKind::SysM
                | FieldKind::MsrMask
                | FieldKind::Op
                | FieldKind::Rotate
                | FieldKind::RegShiftType
        );
        self.is_shift() || own || self.bits.len() == 1
    }

    /// Whether it is of `kinds`.
    pub(crate) fn of(&self, kinds: &[FieldKind]) -> bool {
        kinds.contains(&self.kind)
    }
}

/// The fields of the encoding `at` of the tables, `rule`'s, in pattern order: each named by `rule`'s letter of its
/// bits ('?' where the pattern has none, which `rules/typed.rs` checks), with its type's values.
pub(crate) fn fields(at: (usize, usize), rule: &Rule) -> Vec<Field> {
    let (i, e) = at;
    let encoding = &TABLES.instructions()[i].encodings()[e];
    let all = encoding.fields().iter().enumerate();
    all.filter_map(|(k, field)| {
        let levels = values(&FieldAt::new(at, k))?;
        let bits = bits(field);
        Some(Field {
            letter: rule.letter(bits).unwrap_or('?'),
            kind: field.kind(),
            bits,
            levels,
        })
    })
    .collect()
}

/// The indices of `instruction`'s `encoding` in the tables.
#[cfg(test)]
pub(crate) fn at(instruction: &str, encoding: &str) -> (usize, usize) {
    let all = TABLES.instructions().iter();
    let i = all
        .into_iter()
        .position(|e| e.name() == instruction)
        .unwrap();
    let encodings = TABLES.instructions()[i].encodings().iter();
    (
        i,
        encodings
            .into_iter()
            .position(|x| x.name() == encoding)
            .unwrap(),
    )
}

/// The column of the field `name` of `instruction`'s `encoding`.
#[cfg(test)]
pub(crate) fn column(instruction: &str, encoding: &str, name: &str) -> FieldAt {
    let (i, e) = at(instruction, encoding);
    let fields = TABLES.instructions()[i].encodings()[e].fields();
    let k = fields.iter().position(|f| f.name() == name).unwrap();
    FieldAt::new((i, e), k)
}

#[cfg(test)]
mod tests;
