//! The test values of the Armv8-M field types ([`sim_arch_armv8m::fields`]), the levels of the plan's
//! field columns: each type defines its values in its own implementation, so the architecture's crate holds no test
//! knowledge. A type whose values are its own (`FirstCond`, `SysM`, `MsrMask`, `BarrierOption`, `Hint`, `Op<N>`,
//! `Rotate`, `RegShiftType`) lists every value of its field: the plan keeps those the decoder accepts given the fields
//! before it ([`Field::is_own`]).
//!
//! An encoding's fields ([`fields`]) are the decoder's, but its should-be fields, each with its name, its type's kind,
//! its bits, and its test values; [`Fields`] reads them in a word by name.

use sim::desc::__private::{Encoding, EncodingField};
use sim_arch_armv8m::Armv8m;
#[cfg(test)]
use sim_arch_armv8m::descriptions::TABLES;
use sim_arch_armv8m::fields::{
    BarrierOption, Base, BranchOffset, Cond, Double, Dst, DstPc, FieldKind, FirstCond, Flag, Hint,
    Imm, Index, ItMask, ModImm, MsrMask, Op, Opaque, RegList, RegShiftType, Rotate, SBit,
    ShiftAmount, ShiftType, Single, Src, SrcDst, SrcDstPc, SysM, Target, WbBase,
};

use super::values::patterns;
use crate::tables;

/// A field of an encoding: the column whose values its type gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldAt {
    encoding: &'static Encoding<Armv8m>,
    field: usize,
}

/// A level of a column: a value, and a shift type's amount (0 for the others).
pub(crate) type Level = (u32, u32);

impl FieldAt {
    /// The field `field`, its index in [`Encoding::fields`], of the encoding `e` of the instruction `i` of the tables.
    pub(crate) fn new((i, e): (usize, usize), field: usize) -> Self {
        Self {
            encoding: tables::encoding((i, e)),
            field,
        }
    }

    /// The field.
    fn field(&self) -> &'static EncodingField<Armv8m> {
        &self.encoding.fields()[self.field]
    }

    /// The field's width.
    fn width(&self) -> u32 {
        self.field().parts().iter().map(|&(_, width)| width).sum()
    }

    /// All ones of the field's width.
    fn ones(&self) -> u32 {
        u32::MAX >> (32 - self.width())
    }

    /// Every value of the field's width, a level of its own: each register, or each value of a type of values of its
    /// own, of which the plan keeps those the decoder accepts.
    fn every(&self) -> Vec<Level> {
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

/// The bits of `field` in a word; an FP register's value is its number.
pub(crate) fn bits(field: &EncodingField<Armv8m>) -> Bits {
    let parts = field.parts().iter();
    let bits = Bits::new(parts.fold(0, |mask, &(lowest, width)| {
        mask | (u32::MAX >> (32 - width)) << lowest
    }));
    match field.kind() {
        FieldKind::Single(turn) | FieldKind::Double(turn) => Bits { turn, ..bits },
        _ => bits,
    }
}

/// The fixed bits of `encoding`'s words: its pattern's, and its should-be fields' at their values.
pub(crate) fn fixed(encoding: &Encoding<Armv8m>) -> u32 {
    let fields = encoding.fields().iter();
    fields.fold(encoding.pattern().value(), |w, f| match f.kind() {
        FieldKind::ShouldBe(v) => w | bits(f).deposit(v),
        _ => w,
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

/// The bits of a field in the word, as a mask; its value's bits are the mask's, the lowest first, as the decoder joins
/// a field's parts in pattern order. The value of an FP register's five bits is their rotation to the left by `turn`, the
/// register's number; the others' `turn` is 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bits {
    mask: u32,
    turn: u32,
}

impl Bits {
    /// No bit: a field the encoding hasn't.
    pub(crate) const NONE: Self = Self::new(0);

    /// The bits of `mask`.
    pub(crate) const fn new(mask: u32) -> Self {
        Self { mask, turn: 0 }
    }

    /// The number of them.
    pub(crate) const fn len(self) -> usize {
        self.mask.count_ones() as usize
    }

    /// The word of the field's value `v`: its bits at these.
    pub(crate) const fn deposit(self, v: u32) -> u32 {
        if self.mask == 0 {
            return 0;
        }
        let v = if self.turn == 0 {
            v
        } else {
            rotated(v, 5 - self.turn)
        };
        // Bits next to each other: the value shifted there, as `extract` reads them.
        let low = self.mask >> self.mask.trailing_zeros();
        if low & low.wrapping_add(1) == 0 {
            return v << self.mask.trailing_zeros() & self.mask;
        }
        let (mut mask, mut v, mut word) = (self.mask, v, 0);
        while mask != 0 {
            word |= (v & 1) << mask.trailing_zeros();
            mask &= mask - 1;
            v >>= 1;
        }
        word
    }

    /// The field's value in `word`: its bits there, the inverse of [`Bits::deposit`].
    pub(crate) const fn extract(self, word: u32) -> u32 {
        if self.mask == 0 {
            return 0;
        }
        let low = self.mask >> self.mask.trailing_zeros();
        let (mut mask, mut v, mut weight) = (self.mask, 0, 0);
        if low & low.wrapping_add(1) == 0 {
            (mask, v) = (0, word >> self.mask.trailing_zeros() & low);
        }
        while mask != 0 {
            v |= (word >> mask.trailing_zeros() & 1) << weight;
            mask &= mask - 1;
            weight += 1;
        }
        if self.turn == 0 {
            v
        } else {
            rotated(v, self.turn)
        }
    }
}

/// The five low bits of `v` rotated to the left by `turn`, below 5.
const fn rotated(v: u32, turn: u32) -> u32 {
    let v = v & 0b1_1111;
    (v << turn | v >> (5 - turn)) & 0b1_1111
}

/// The field values of one instruction word, read by the decoder's names.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fields<'f> {
    word: u32,
    fields: &'f [Field],
}

impl<'f> Fields<'f> {
    /// The fields `fields` of `word` (a halfword, or `hw1:hw2`).
    pub(crate) const fn new(word: u32, fields: &'f [Field]) -> Self {
        Self { word, fields }
    }

    /// The value of the field `name`, 0 if the encoding has none.
    pub(crate) fn get(self, name: &str) -> u32 {
        let field = self.fields.iter().find(|f| f.name == name);
        field.map_or(0, |f| f.bits.extract(self.word))
    }

    /// The value of the first field of the kind `kind`, 0 if the encoding has none.
    pub(crate) fn of_kind(self, kind: FieldKind) -> u32 {
        let field = self.fields.iter().find(|f| f.kind == kind);
        field.map_or(0, |f| f.bits.extract(self.word))
    }

    /// The word.
    pub(crate) const fn word(self) -> u32 {
        self.word
    }
}

/// The values of a field type's column, the levels of the plan.
pub(crate) trait TestValues {
    /// The levels of `column`, a field of this type.
    fn values(column: &FieldAt) -> Vec<Level>;
}

/// The register types: each register a level of its own.
impl<const N: u32> TestValues for Src<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for Dst<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for SrcDst<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for Base<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for WbBase<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for Index<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for DstPc {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for SrcDstPc {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for Target {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const R: u32> TestValues for Single<R> {
    // #[gamma::skip(fn_value.empty_collection, reason = "a register of the FPU is chosen by its bank; its type's values only fill the rest of a probed word, where any of them gives the same inputs")]
    // #[gamma::skip(fn_value.one_element, reason = "a register of the FPU is chosen by its bank; its type's values only fill the rest of a probed word, where any of them gives the same inputs")]
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const R: u32> TestValues for Double<R> {
    // #[gamma::skip(fn_value.empty_collection, reason = "a register of the FPU is chosen by its bank; its type's values only fill the rest of a probed word, where any of them gives the same inputs")]
    // #[gamma::skip(fn_value.one_element, reason = "a register of the FPU is chosen by its bank; its type's values only fill the rest of a probed word, where any of them gives the same inputs")]
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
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

/// A register list: all registers, the lowest alone, the highest alone, the [`patterns`], their complements (a list with
/// gaps, its order, its count), and the empty list, which a list beside the pc or LR (POP, PUSH) may be and which is
/// UNPREDICTABLE else.
impl<const N: u32> TestValues for RegList<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        let (ones, width) = (column.ones(), column.width() as usize);
        let values = [ones, 1, 1 << (width - 1)].into_iter();
        let values = values
            .chain(patterns(width))
            .chain(patterns(width).map(|p| ones & !p))
            .chain([0]);
        distinct(values.map(plain))
    }
}

/// The immediates, and the bits whose values are no class of their own: a branch offset, a flag, the S bit, the
/// coprocessor bits.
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

impl<const N: u32> TestValues for Opaque<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.immediates()
    }
}

/// The types of values of their own: every value, of which the plan keeps those the decoder accepts.
impl TestValues for BarrierOption {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for FirstCond {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for SysM {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for MsrMask {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for Hint {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl<const N: u32> TestValues for Op<N> {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for Rotate {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
    }
}

impl TestValues for RegShiftType {
    fn values(column: &FieldAt) -> Vec<Level> {
        column.every()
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
        FieldKind::Single(_) => Single::<0>::values,
        FieldKind::Double(_) => Double::<0>::values,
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
    /// Its name in the decode tables, its column's.
    pub(crate) name: &'static str,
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

    /// Whether it names an FP register.
    pub(crate) const fn is_fp(&self) -> bool {
        matches!(self.kind, FieldKind::Single(_) | FieldKind::Double(_))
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
        self.is_shift() || self.is_own() && !self.is_number() || self.bits.len() == 1
    }

    /// Whether its values are its own: every value of its field, of which the plan keeps those the decoder accepts given
    /// the fields before it.
    pub(crate) const fn is_own(&self) -> bool {
        matches!(
            self.kind,
            FieldKind::FirstCond
                | FieldKind::SysM
                | FieldKind::MsrMask
                | FieldKind::BarrierOption
                | FieldKind::Hint
                | FieldKind::Op
                | FieldKind::Rotate
                | FieldKind::RegShiftType
        )
    }

    /// Whether the plan probes its values for the UNPREDICTABLE edges, of a field that names no register and is no shift's
    /// amount: one of values on a line, not a shift, a type of values of its own, or one bit.
    pub(crate) fn is_probed(&self) -> bool {
        !(self.is_shift() || self.is_own() || self.bits.len() == 1)
    }

    /// Whether it is of `kinds`.
    pub(crate) fn of(&self, kinds: &[FieldKind]) -> bool {
        kinds.contains(&self.kind)
    }
}

/// The fields of the encoding `at` of the tables in pattern order, by their first bits, but the should-be ones: each
/// with its name, its type's kind, its bits, and its type's values.
pub(crate) fn fields(at: (usize, usize)) -> Vec<Field> {
    let encoding = tables::encoding(at);
    let all = encoding.fields().iter().enumerate();
    all.filter_map(|(k, field)| {
        let levels = values(&FieldAt::new(at, k))?;
        let bits = bits(field);
        Some(Field {
            name: field.name(),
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
        .expect("the name is in the tables");
    let encodings = TABLES.instructions()[i].encodings().iter();
    (
        i,
        encodings
            .into_iter()
            .position(|x| x.name() == encoding)
            .expect("the name is in the tables"),
    )
}

/// The column of the field `name` of `instruction`'s `encoding`.
#[cfg(test)]
pub(crate) fn column(instruction: &str, encoding: &str, name: &str) -> FieldAt {
    let (i, e) = at(instruction, encoding);
    let fields = TABLES.instructions()[i].encodings()[e].fields();
    let k = fields
        .iter()
        .position(|f| f.name() == name)
        .expect("the field is in the encoding");
    FieldAt::new((i, e), k)
}

#[cfg(test)]
mod tests;
