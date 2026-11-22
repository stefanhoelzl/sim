//! Blocks, operations and terminators. Exact semantics: [`crate::semantics`] and the `eval` module.

use smallvec::SmallVec;

use crate::RegId;
use crate::types::{HelperId, LabelId, TrapId, Val, WaitKind};
use sim_types::{AccessKind, Size};

/// A translated guest block: straight-line ops with forward-only branches, ending in one terminator.
///
/// Well-formed by construction (crates/sim-engine/README.md "Trust boundary"): only the
/// [`Builder`](crate::Builder) creates a block (also [`Block::replay`]), and only the passes in
/// [`crate::passes`] change one, keeping it well-formed. [`Block::try_map_regs`] changes only the register operands, into
/// another type `R` (default [`RegId`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block<R = RegId> {
    pub(crate) entry_pc: u32,
    pub(crate) ops: Vec<Op<R>>,
    pub(crate) exit: Terminator,
}

impl Block {
    /// A block the builder has checked.
    pub(crate) const fn new(entry_pc: u32, ops: Vec<Op>, exit: Terminator) -> Self {
        Self {
            entry_pc,
            ops,
            exit,
        }
    }
}

impl<R> Block<R> {
    /// The block with each register operand replaced by `f(reg, ty)` (`ty`: the type of the access), called in
    /// program order, or the first error of `f`: how a consumer resolves the registers once (the JIT's plan gives
    /// each access its state slot). Keeps the block well-formed: only register operands change.
    ///
    /// # Errors
    /// The first error `f` returns.
    pub fn try_map_regs<S, E>(
        self,
        mut f: impl FnMut(R, crate::Ty) -> Result<S, E>,
    ) -> Result<Block<S>, E> {
        let ops = self
            .ops
            .into_iter()
            .map(|op| op.try_map_reg(&mut f))
            .collect::<Result<Vec<_>, E>>()?;
        Ok(Block {
            entry_pc: self.entry_pc,
            ops,
            exit: self.exit,
        })
    }

    /// Guest address of the first instruction.
    #[must_use]
    pub const fn entry_pc(&self) -> u32 {
        self.entry_pc
    }

    /// The operations in program order.
    #[must_use]
    pub fn ops(&self) -> &[Op<R>] {
        &self.ops
    }

    /// How the block exits.
    #[must_use]
    pub const fn exit(&self) -> Terminator {
        self.exit
    }

    /// Releases the op buffer's unused capacity, which the passes leave: for a block that is kept.
    pub fn shrink_to_fit(&mut self) {
        self.ops.shrink_to_fit();
    }
}

/// A translated guest block and the guest bytes it was decoded from: what a front-end produces and the JIT
/// compiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Translation {
    /// The block.
    pub block: Block,
    /// Number of guest bytes from `block.entry_pc` the block covers (for code-write detection).
    pub len: u32,
    /// Whether the block's last instruction leaves the front-end's default entry state (`Entry::default()`, Thumb:
    /// outside an IT block), so that every exit enters its successor in it: false for a block cut inside a
    /// construct that spans instructions (Thumb: by `max_instrs` or a fetch failure inside an IT block). The JIT
    /// chains the exits of a whole block at the default entry state only if it is true (crates/sim-engine/README.md
    /// "Block chaining").
    pub leaves_default: bool,
}

/// Where a block starts: its PC and the front-end's entry state there.
///
/// The entry state is the state beyond the PC that translation
/// depends on, e.g. Thumb ITSTATE; `()` if there is none. Together they key a translated block
/// (specs/architecture/core-machine.md "Translation inputs").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BlockStart<E> {
    /// Guest address of the first instruction.
    pub pc: u32,
    /// The entry state.
    pub entry: E,
}

/// Two-operand integer operations. Operands and result have the same type; all operations are pure and
/// total (no traps). Signed variants read the operands as two's complement of the type's width.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// Wrapping addition.
    Add,
    /// Wrapping subtraction.
    Sub,
    /// Low half of the product.
    Mul,
    /// High half of the double-width product, both operands signed.
    MulHiSigned,
    /// High half of the double-width product, both operands unsigned.
    MulHiUnsigned,
    /// High half of the double-width product, first operand signed, second unsigned.
    MulHiSignedUnsigned,
    /// Unsigned division.
    DivUnsigned(DivByZero),
    /// Signed division (truncating towards zero).
    DivSigned(DivSemantics),
    /// Unsigned remainder.
    RemUnsigned(DivByZero),
    /// Signed remainder (sign of the dividend).
    RemSigned(DivSemantics),
    /// Bitwise and.
    And,
    /// Bitwise or.
    Or,
    /// Bitwise exclusive or.
    Xor,
    /// Shift left; an amount (unsigned) of at least the width gives 0.
    Shl,
    /// Logical shift right; an amount of at least the width gives 0.
    LShr,
    /// Arithmetic shift right; an amount of at least the width fills with the sign bit.
    AShr,
    /// Rotate right by the amount modulo the width.
    RotR,
    /// Rotate left by the amount modulo the width.
    RotL,
    /// Signed saturating addition (clamped to the type's signed range).
    SatAddSigned,
    /// Unsigned saturating addition (clamped to the type's maximum).
    SatAddUnsigned,
    /// Signed saturating subtraction.
    SatSubSigned,
    /// Unsigned saturating subtraction (clamped at zero).
    SatSubUnsigned,
}

/// Result of a division or remainder by zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DivByZero {
    /// The result is 0 (Arm SDIV/UDIV with trapping disabled).
    Zero,
    /// The result has all bits set (RISC-V DIV/DIVU).
    AllOnes,
    /// The result is the dividend (RISC-V REM/REMU).
    Dividend,
}

/// Result of the signed overflow case `MIN / -1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DivOverflow {
    /// Quotient `MIN`, remainder 0 (two's-complement wrap; Arm and RISC-V).
    Wrap,
    /// Quotient `MAX`, remainder -1 (so that `a = q * b + r` still holds).
    Saturate,
}

/// Explicit semantics of a signed division or remainder at its two exceptional inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DivSemantics {
    /// Result when the divisor is zero (checked before overflow).
    pub by_zero: DivByZero,
    /// Result for `MIN / -1`.
    pub overflow: DivOverflow,
}

/// One-operand integer operations. Unless stated otherwise the result has the operand's type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnOp {
    /// Bitwise not (the only operation allowed on `I1` besides conversions).
    Not,
    /// Two's-complement negation (wrapping).
    Neg,
    /// Number of leading zero bits; the width for 0.
    Clz,
    /// Reverse the byte order (`I16`, `I32`, `I64`).
    ByteSwap,
    /// Reverse the bit order.
    BitReverse,
    /// Zero-extend to the wider result type.
    ZeroExtend,
    /// Sign-extend to the wider result type.
    SignExtend,
    /// Keep the low bits of the narrower result type.
    Truncate,
    /// Clamp the operand, read as signed, to the signed `n`-bit range (1 <= n <= width; Arm SSAT).
    SatSigned(u8),
    /// Clamp the operand, read as signed, to `0 ..= 2^n - 1` (0 <= n < width; Arm USAT).
    SatUnsigned(u8),
}

/// Integer comparisons; the result is `I1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CmpOp {
    /// Equal.
    Eq,
    /// Not equal.
    Ne,
    /// Signed less than.
    LtSigned,
    /// Signed less than or equal.
    LeSigned,
    /// Signed greater than.
    GtSigned,
    /// Signed greater than or equal.
    GeSigned,
    /// Unsigned less than.
    LtUnsigned,
    /// Unsigned less than or equal.
    LeUnsigned,
    /// Unsigned greater than.
    GtUnsigned,
    /// Unsigned greater than or equal.
    GeUnsigned,
}

/// One IR operation. Field order of tuple variants: results first, then operands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op<R = RegId> {
    /// Start of a guest instruction (cost accounting, precise PC); never inside a conditional region.
    InstrStart {
        /// Guest address of the instruction.
        pc: u32,
        /// Cycles the instruction costs (folded into the block total).
        cycles: u16,
    },
    /// `dst = reg`; every access to one register in a block uses the same type.
    GetReg(Val, R),
    /// `reg = val`.
    SetReg(R, Val),
    /// `dst = constant` (the constant must fit the type).
    Const(Val, u64),
    /// `dst = a op b`.
    Bin(Val, BinOp, Val, Val),
    /// `dst = op a`.
    Un(Val, UnOp, Val),
    /// `dst = a op b` (`dst: I1`).
    Cmp(Val, CmpOp, Val, Val),
    /// `dst = cond ? if_true : if_false` as `Select(dst, cond, if_true, if_false)`.
    Select(Val, Val, Val, Val),
    /// `res = a + b + carry_in` with unsigned carry out and signed overflow (`I1`, optional).
    AddCarry {
        /// Wrapped sum.
        res: Val,
        /// Unsigned carry out of the top bit.
        carry: Option<Val>,
        /// Signed overflow.
        overflow: Option<Val>,
        /// First operand.
        a: Val,
        /// Second operand.
        b: Val,
        /// Carry in (`I1`).
        carry_in: Val,
    },
    /// `res = a - b - borrow_in` with unsigned borrow out and signed overflow (`I1`, optional).
    SubBorrow {
        /// Wrapped difference.
        res: Val,
        /// Unsigned borrow (`a < b + borrow_in`); Arm's C flag is its negation.
        borrow: Option<Val>,
        /// Signed overflow.
        overflow: Option<Val>,
        /// Minuend.
        a: Val,
        /// Subtrahend.
        b: Val,
        /// Borrow in (`I1`).
        borrow_in: Val,
    },
    /// Memory read of `size` at `addr: I32`, zero- or sign-extended to `dst`'s type (at least `size` wide).
    Load {
        /// Loaded value.
        dst: Val,
        /// Address.
        addr: Val,
        /// Access size.
        size: Size,
        /// Sign-extend instead of zero-extend.
        signed: bool,
        /// Access kind, as the instruction says.
        kind: AccessKind,
        /// Made with unprivileged rights whatever the core's privilege (Arm `LDRT`, ...); the machine turns it
        /// into the bus attribute `sim_types::Attrs::privilege`.
        unprivileged: bool,
    },
    /// Memory write of the low `size` bits of `val` at `addr: I32`.
    Store {
        /// Address.
        addr: Val,
        /// Value (at least `size` wide).
        val: Val,
        /// Access size.
        size: Size,
        /// Access kind, as the instruction says.
        kind: AccessKind,
        /// Made with unprivileged rights whatever the core's privilege (Arm `STRT`, ...).
        unprivileged: bool,
    },
    /// Call into the front-end's helper table; may read and write any guest state and fault.
    Helper {
        /// Result, if the helper returns one.
        dst: Option<Val>,
        /// Helper table entry.
        id: HelperId,
        /// Arguments.
        args: SmallVec<[Val; 4]>,
    },
    /// Target of forward [`Op::BranchIf`]s; defined exactly once.
    Label(LabelId),
    /// Skip forward to the label if `cond: I1` is 1.
    BranchIf(Val, LabelId),
}

/// How a block exits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Terminator {
    /// Continue at a constant guest address.
    Jump(u32),
    /// Continue at `taken` if `cond: I1` is 1, else at `not_taken`.
    Branch {
        /// Condition.
        cond: Val,
        /// Target if 1.
        taken: u32,
        /// Target if 0.
        not_taken: u32,
    },
    /// Continue at a computed address (`I32`).
    Indirect(Val),
    /// Report a synchronous event to the core model.
    Trap(TrapId),
    /// Report a wait instruction to the core model.
    Wait(WaitKind),
}

impl<R> Op<R> {
    /// Calls `f` for every value the op reads.
    pub fn for_each_use(&self, mut f: impl FnMut(Val)) {
        match self {
            Self::SetReg(_, v) | Self::Un(_, _, v) | Self::BranchIf(v, _) => f(*v),
            Self::Bin(_, _, a, b) | Self::Cmp(_, _, a, b) => {
                f(*a);
                f(*b);
            }
            Self::Select(_, c, a, b) => {
                f(*c);
                f(*a);
                f(*b);
            }
            Self::AddCarry {
                a, b, carry_in: c, ..
            }
            | Self::SubBorrow {
                a, b, borrow_in: c, ..
            } => {
                f(*a);
                f(*b);
                f(*c);
            }
            Self::Load { addr, .. } => f(*addr),
            Self::Store { addr, val, .. } => {
                f(*addr);
                f(*val);
            }
            Self::Helper { args, .. } => args.iter().copied().for_each(f),
            Self::InstrStart { .. } | Self::GetReg(..) | Self::Const(..) | Self::Label(_) => {}
        }
    }

    /// Calls `f` for every value the op defines.
    pub fn for_each_def(&self, mut f: impl FnMut(Val)) {
        match self {
            Self::GetReg(d, _)
            | Self::Const(d, _)
            | Self::Bin(d, ..)
            | Self::Un(d, ..)
            | Self::Cmp(d, ..)
            | Self::Select(d, ..)
            | Self::Load { dst: d, .. } => f(*d),
            Self::AddCarry {
                res,
                carry: c,
                overflow: o,
                ..
            }
            | Self::SubBorrow {
                res,
                borrow: c,
                overflow: o,
                ..
            } => {
                f(*res);
                c.iter().chain(o).copied().for_each(f);
            }
            Self::Helper { dst, .. } => dst.iter().copied().for_each(f),
            Self::InstrStart { .. }
            | Self::SetReg(..)
            | Self::Store { .. }
            | Self::Label(_)
            | Self::BranchIf(..) => {}
        }
    }
}

impl<R> Op<R> {
    /// The op with its register operand (if any) replaced by `map(reg, ty)`.
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per op variant: every variant changes type, so none can be passed through"
    )]
    fn try_map_reg<S, E>(
        self,
        map: &mut impl FnMut(R, crate::Ty) -> Result<S, E>,
    ) -> Result<Op<S>, E> {
        Ok(match self {
            Self::GetReg(d, r) => Op::GetReg(d, map(r, d.ty())?),
            Self::SetReg(r, v) => Op::SetReg(map(r, v.ty())?, v),
            Self::InstrStart { pc, cycles } => Op::InstrStart { pc, cycles },
            Self::Const(d, c) => Op::Const(d, c),
            Self::Bin(d, o, a, b) => Op::Bin(d, o, a, b),
            Self::Un(d, o, a) => Op::Un(d, o, a),
            Self::Cmp(d, o, a, b) => Op::Cmp(d, o, a, b),
            Self::Select(d, c, a, b) => Op::Select(d, c, a, b),
            Self::AddCarry {
                res,
                carry,
                overflow,
                a,
                b,
                carry_in,
            } => Op::AddCarry {
                res,
                carry,
                overflow,
                a,
                b,
                carry_in,
            },
            Self::SubBorrow {
                res,
                borrow,
                overflow,
                a,
                b,
                borrow_in,
            } => Op::SubBorrow {
                res,
                borrow,
                overflow,
                a,
                b,
                borrow_in,
            },
            Self::Load {
                dst,
                addr,
                size,
                signed,
                kind,
                unprivileged,
            } => Op::Load {
                dst,
                addr,
                size,
                signed,
                kind,
                unprivileged,
            },
            Self::Store {
                addr,
                val,
                size,
                kind,
                unprivileged,
            } => Op::Store {
                addr,
                val,
                size,
                kind,
                unprivileged,
            },
            Self::Helper { dst, id, args } => Op::Helper { dst, id, args },
            Self::Label(l) => Op::Label(l),
            Self::BranchIf(c, l) => Op::BranchIf(c, l),
        })
    }
}

impl Terminator {
    /// The value the terminator reads, if any.
    #[must_use]
    pub const fn used(&self) -> Option<Val> {
        match self {
            Self::Branch { cond: v, .. } | Self::Indirect(v) => Some(*v),
            Self::Jump(_) | Self::Trap(_) | Self::Wait(_) => None,
        }
    }
}
