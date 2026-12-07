//! The test values of the Armv8-M field types (specs/planned/hw-oracle/typed-fields.md): each type defines the values
//! of its column, the levels of the plan, so the ISA crate holds no test knowledge. A type whose values are its own
//! (`FirstCond`, `SysM`, `MsrMask`, `Hint`, `Op<N>`, `Rotate`, `RegShiftType`) lists none: its values are those the
//! decode tables accept, enumerated. The plan still reads the rules; the unit test of the rules compares the two
//! (`rules/typed.rs`), and the plan from the decoder takes these.

use sim::desc::__private::{Encoding, EncodingField};
use sim::desc::Field;
use sim_isa_armv8m::Armv8m;
use sim_isa_armv8m::descriptions::TABLES;
use sim_isa_armv8m::fields::{
    BarrierOption, Base, BranchOffset, Cond, Dst, DstPc, FieldKind, FirstCond, Flag, Hint, Imm,
    Index, ItMask, ModImm, MsrMask, Op, Opaque, RegList, RegShiftType, Rotate, SBit, ShiftAmount,
    ShiftType, Src, SrcDst, SrcDstPc, SysM, Target, WbBase,
};

use super::values::levels;
use crate::format::Insn;
use crate::rules::Kind;

/// A field of an encoding: the column whose values its type gives.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Column {
    /// The indices of the instruction in the tables and of the encoding in its entry.
    at: (usize, usize),
    encoding: &'static Encoding<Armv8m>,
    field: usize,
}

/// A level of a column: a value, and a shift type's amount (0 for the others).
type Level = (u32, u32);

/// The most bits an enumeration of an encoding's words varies.
const ENUMERATED: u32 = 15;

impl Column {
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

    /// The levels of the rules' `kind` at the field's width.
    fn levels(&self, kind: Kind) -> Vec<Level> {
        levels(kind, width(self.field()) as usize)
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
        values.into_iter().map(|v| (v, 0)).collect()
    }

    /// Whether the tables give `word` this encoding.
    fn is_this(&self, word: u32) -> bool {
        let found = match Insn::from_word(word, self.encoding.pattern().bits() == 32) {
            Insn::Narrow(hw) => TABLES.find16(hw),
            Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
        };
        found == Some(self.at)
    }
}

/// The width of `field`: the sum of its parts'.
fn width(field: &EncodingField<Armv8m>) -> u32 {
    field.parts().iter().map(|&(_, width)| width).sum()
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

/// The values of a field type's column, the levels of the plan.
pub(crate) trait TestValues {
    /// The levels of `column`, a field of this type.
    fn values(column: &Column) -> Vec<Level>;
}

/// The register types: each register a level of its own.
impl<const N: u32> TestValues for Src<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl<const N: u32> TestValues for Dst<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl<const N: u32> TestValues for SrcDst<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl<const N: u32> TestValues for Base<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl<const N: u32> TestValues for WbBase<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl<const N: u32> TestValues for Index<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl TestValues for DstPc {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl TestValues for SrcDstPc {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

impl TestValues for Target {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Reg)
    }
}

/// A branch's condition: each of 0 to 13.
impl TestValues for Cond {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Cond)
    }
}

/// IT's mask: each, of a block of 1 to 4 instructions.
impl TestValues for ItMask {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Mask)
    }
}

impl TestValues for ModImm {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::ModImm)
    }
}

/// A shift type, each with four amounts: the levels of a shift don't read the letter of its amount.
impl TestValues for ShiftType {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Shift('i'))
    }
}

/// The amount of a shift, which the shift type's levels hold: one level.
impl TestValues for ShiftAmount {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Amount)
    }
}

impl<const N: u32> TestValues for RegList<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::List)
    }
}

/// The immediates, and the bits whose values are no class of their own: a branch offset, a flag, the S bit, a
/// barrier's option (which the decode functions take alike), the coprocessor bits.
impl<const N: u32> TestValues for Imm<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

impl<const N: u32> TestValues for BranchOffset<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

impl TestValues for Flag {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

impl TestValues for SBit {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

impl TestValues for BarrierOption {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

impl<const N: u32> TestValues for Opaque<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.levels(Kind::Imm)
    }
}

/// The types of values of their own: those the decode tables accept.
impl TestValues for FirstCond {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for SysM {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for MsrMask {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for Hint {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl<const N: u32> TestValues for Op<N> {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for Rotate {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

impl TestValues for RegShiftType {
    fn values(column: &Column) -> Vec<Level> {
        column.accepted()
    }
}

/// A type's kind with its values.
type Typed = (FieldKind, fn(&Column) -> Vec<Level>);

/// The kind of the field type `T` of `W` bits with its values.
fn typed<T: Field<Armv8m, W> + TestValues, const W: u32>() -> Typed {
    (T::KIND, T::values)
}

/// The field types of the descriptions, each by its kind: a type of several widths once, at one of them, since a kind
/// has no width and the values read the column's.
fn types() -> [Typed; 28] {
    [
        typed::<Src<4>, 4>(),
        typed::<Dst<4>, 4>(),
        typed::<SrcDst<4>, 4>(),
        typed::<Base<4>, 4>(),
        typed::<WbBase<4>, 4>(),
        typed::<Index<4>, 4>(),
        typed::<DstPc, 4>(),
        typed::<SrcDstPc, 4>(),
        typed::<Target, 4>(),
        typed::<Cond, 4>(),
        typed::<FirstCond, 4>(),
        typed::<ItMask, 4>(),
        typed::<ModImm, 12>(),
        typed::<ShiftType, 2>(),
        typed::<ShiftAmount, 5>(),
        typed::<RegShiftType, 2>(),
        typed::<Rotate, 2>(),
        typed::<RegList<13>, 13>(),
        typed::<BranchOffset<11>, 11>(),
        typed::<Imm<12>, 12>(),
        typed::<Flag, 1>(),
        typed::<SBit, 1>(),
        typed::<SysM, 8>(),
        typed::<MsrMask, 2>(),
        typed::<BarrierOption, 4>(),
        typed::<Hint, 4>(),
        typed::<Op<4>, 4>(),
        typed::<Opaque<16>, 16>(),
    ]
}

/// The values of `column`'s type, `None` for a kind of no type of [`types`]: should-be bits have no values, but
/// their value.
pub(crate) fn values(column: &Column) -> Option<Vec<Level>> {
    let kind = column.field().kind();
    let all = types();
    let typed = all.iter().find(|(k, _)| *k == kind);
    typed.map(|(_, values)| values(column))
}
