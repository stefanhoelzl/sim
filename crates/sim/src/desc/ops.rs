//! The ops the output of `#[ir]` calls.
//!
//! There is one `const fn` per op of the IR and per operator, each adding its nodes to the builder. A
//! description's built-in functions (`load`, `store`, `raise`, `unpredictable`, `word`, `bits`,
//! `asr`, ...) are these, under the same names.

use super::ir::{BinOp, Builder, Op, V, Var};
use super::state::{RegisterFile, RegisterIndex, Slot};
use super::value::{Arithmetic, Bits, Bool, IrType, Logic, RegNotPc, Word, mask};
use crate::memory::{Align, Width};

/// The width of a node of type `T`.
#[expect(clippy::cast_possible_truncation, reason = "a width is 1 to 32 bits")]
const fn width<T: IrType>() -> u8 {
    T::BITS as u8
}

/// A node of type `T` with operands `a` and `b`.
const fn value<T: IrType>(b: &mut Builder, op: Op, (x, y): (u16, u16)) -> V<T> {
    V::at(b.push(op, width::<T>(), (x, y, 0)))
}

/// A node without a value.
const fn effect(b: &mut Builder, op: Op, (x, y): (u16, u16)) {
    b.push(op, 0, (x, y, 0));
}

const fn binary<T: IrType, R: IrType>(b: &mut Builder, op: BinOp, x: V<T>, y: V<T>) -> V<R> {
    value(b, Op::Binary(op), (x.index(), y.index()))
}

/// A constant of type `T`: the low [`IrType::BITS`] bits of `value`.
pub const fn lit<T: IrType>(b: &mut Builder, value: u32) -> V<T> {
    V::at(b.push(Op::Const(value & mask(T::BITS)), width::<T>(), (0, 0, 0)))
}

/// The instance's argument word `index`, a field of the instruction `S` of type `T`; `field` only names it.
pub const fn arg<S, T: IrType>(b: &mut Builder, index: u8, field: fn(&S) -> &T) -> V<T> {
    let _ = field;
    value(b, Op::Arg(index), (0, 0))
}

/// The root's value input `index`.
pub const fn input<T: IrType>(b: &mut Builder, index: u8) -> V<T> {
    value(b, Op::Input(index), (0, 0))
}

/// The state word `slot`.
#[expect(clippy::cast_possible_truncation, reason = "a slot index is a u16")]
pub const fn get<T: IrType>(b: &mut Builder, slot: Slot<T>) -> V<T> {
    value(b, Op::Get(slot.index() as u16), (0, 0))
}

/// Writes `value` into the state word `slot`.
#[expect(clippy::cast_possible_truncation, reason = "a slot index is a u16")]
pub const fn set<T: IrType>(b: &mut Builder, slot: Slot<T>, value: V<T>) {
    effect(b, Op::Set(slot.index() as u16), (value.index(), 0));
}

/// The register `n` of `file`.
pub const fn get_register<T: IrType, N: RegisterIndex>(
    b: &mut Builder,
    file: RegisterFile<T>,
    n: V<N>,
) -> V<T> {
    value(b, Op::GetRegister(file.base()), (n.index(), 0))
}

/// Writes `value` into the register `n` of `file`.
pub const fn set_register<T: IrType>(
    b: &mut Builder,
    file: RegisterFile<T>,
    n: V<RegNotPc>,
    value: V<T>,
) {
    effect(b, Op::SetRegister(file.base()), (n.index(), value.index()));
}

/// `x + y`, wrapping.
pub const fn add<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Add, x, y)
}

/// `x - y`, wrapping.
pub const fn sub<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Sub, x, y)
}

/// `x * y`, the low bits.
pub const fn mul<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Mul, x, y)
}

/// The high word of the unsigned product.
pub const fn mul_high_unsigned(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Word> {
    binary(b, BinOp::MulHighUnsigned, x, y)
}

/// The high word of the signed product.
pub const fn mul_high_signed(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Word> {
    binary(b, BinOp::MulHighSigned, x, y)
}

/// The unsigned quotient; 0 for `y` 0.
pub const fn div_unsigned(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Word> {
    binary(b, BinOp::DivUnsigned, x, y)
}

/// The signed quotient rounded toward zero; 0 for `y` 0.
pub const fn div_signed(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Word> {
    binary(b, BinOp::DivSigned, x, y)
}

/// `x & y`, also `x && y` (both evaluated).
pub const fn and<T: Logic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::And, x, y)
}

/// `x | y`, also `x || y` (both evaluated).
pub const fn or<T: Logic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Or, x, y)
}

/// `x ^ y`.
pub const fn xor<T: Logic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Xor, x, y)
}

/// `!x`.
pub const fn not<T: Logic>(b: &mut Builder, x: V<T>) -> V<T> {
    value(b, Op::Not, (x.index(), 0))
}

/// `x << y`; 0 for `y` of 32 or more.
pub const fn shl<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Shl, x, y)
}

/// `x >> y`, logical; 0 for `y` of 32 or more.
pub const fn shr<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<T> {
    binary(b, BinOp::Shr, x, y)
}

/// `x` shifted right by `y`, arithmetic; the sign in every bit for `y` of 32 or more.
pub const fn asr(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Word> {
    binary(b, BinOp::Asr, x, y)
}

/// `x == y`.
pub const fn eq<T: IrType>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::Eq, x, y)
}

/// `x != y`.
pub const fn ne<T: IrType>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::Ne, x, y)
}

/// `x < y`, unsigned.
pub const fn lt<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::Less, x, y)
}

/// `x <= y`, unsigned.
pub const fn le<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::LessEqual, x, y)
}

/// `x > y`, unsigned: `y < x`.
pub const fn gt<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::Less, y, x)
}

/// `x >= y`, unsigned: `y <= x`.
pub const fn ge<T: Arithmetic>(b: &mut Builder, x: V<T>, y: V<T>) -> V<Bool> {
    binary(b, BinOp::LessEqual, y, x)
}

/// `x < y`, signed.
pub const fn less_signed(b: &mut Builder, x: V<Word>, y: V<Word>) -> V<Bool> {
    binary(b, BinOp::LessSigned, x, y)
}

/// `if cond { x } else { y }`, both evaluated.
pub const fn select<T: IrType>(b: &mut Builder, cond: V<Bool>, x: V<T>, y: V<T>) -> V<T> {
    V::at(b.push(
        Op::Select,
        width::<T>(),
        (cond.index(), x.index(), y.index()),
    ))
}

/// `x` zero-extended to a word (`UInt`, `ZeroExtend`): the same node.
pub const fn word<T: IrType>(b: &mut Builder, x: V<T>) -> V<Word> {
    let _ = b;
    V::at(x.index())
}

/// The low `N` bits of `x`.
pub const fn bits<const N: u32, T: Arithmetic>(b: &mut Builder, x: V<T>) -> V<Bits<N>> {
    let low = lit::<T>(b, mask(N));
    value(b, Op::Binary(BinOp::And), (x.index(), low.index()))
}

/// The zero-extended value of `width` at `address`, its alignment checked as `align` says.
pub const fn load(b: &mut Builder, address: V<Word>, width: Width, align: Align) -> V<Word> {
    value(b, Op::Load(width, align), (address.index(), 0))
}

/// Writes the low `width` of `value` at `address`, its alignment checked as `align` says.
pub const fn store(b: &mut Builder, address: V<Word>, value: V<Word>, width: Width, align: Align) {
    effect(b, Op::Store(width, align), (address.index(), value.index()));
}

/// Opens a branch taken if `cond`.
pub const fn if_begin(b: &mut Builder, cond: V<Bool>) {
    let index = b.push(Op::If, 0, (cond.index(), 0, 0));
    b.open(index);
}

/// Ends the taken branch and opens the other.
pub const fn else_begin(b: &mut Builder) {
    let index = b.push(Op::Else, 0, (0, 0, 0));
    b.close();
    b.open(index);
}

/// Closes the innermost branch.
pub const fn end_if(b: &mut Builder) {
    b.push(Op::EndIf, 0, (0, 0, 0));
    b.close();
}

/// A variable of type `T`.
pub const fn var_new<T: IrType>(b: &mut Builder) -> Var<T> {
    Var::at(b.push(Op::Var, width::<T>(), (0, 0, 0)))
}

/// A variable holding `value`.
pub const fn var_init<T: IrType>(b: &mut Builder, value: V<T>) -> Var<T> {
    let var = var_new::<T>(b);
    var_set(b, var, value);
    var
}

/// Writes `value` into `var`.
pub const fn var_set<T: IrType>(b: &mut Builder, var: Var<T>, value: V<T>) {
    effect(b, Op::VarSet, (var.index(), value.index()));
}

/// The value of `var`.
pub const fn var_get<T: IrType>(b: &mut Builder, var: Var<T>) -> V<T> {
    value(b, Op::VarGet, (var.index(), 0))
}

/// Runs the root's IR argument `argument`.
pub const fn call(b: &mut Builder, argument: u8) {
    effect(b, Op::Call(argument), (0, 0));
}

/// Ends the run with the exception kind `kind`.
pub const fn raise<T: IrType>(b: &mut Builder, kind: V<T>) {
    effect(b, Op::Raise, (kind.index(), 0));
}

/// UNPREDICTABLE: the instruction ends, and the evaluator's caller resolves it.
pub const fn unpredictable(b: &mut Builder) {
    effect(b, Op::Unpredictable, (0, 0));
}
