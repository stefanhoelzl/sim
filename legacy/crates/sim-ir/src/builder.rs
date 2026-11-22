//! Builder: the only way to create a [`Block`]. It allocates values and labels, appends ops in program order
//! and checks every IR rule (`rules`) as each op is appended.

use std::cell::Cell;

use crate::RegId;
use crate::op::{BinOp, Block, CmpOp, Op, Terminator, UnOp};
use crate::rules::{MAX_INDEX, Rules, VerifyError};
use crate::types::{HelperId, LabelId, Ty, Val};
use sim_types::scratch::{self, Scratch, ScratchSlot};
use sim_types::{AccessKind, Size};
use smallvec::SmallVec;

/// Appends ops to a block under construction, checking every IR rule as it appends; the first violation is
/// sticky (later appends are dropped unchecked) and [`Builder::finish`] returns it.
///
/// ```
/// use sim_ir::*;
/// // ADDS r0, r0, #1 at 0x100, then fall through.
/// let mut b = Builder::new(0x100);
/// b.instr(0x100, 1);
/// let r0 = b.get_reg(Ty::I32, RegId(0));
/// let one = b.constant(Ty::I32, 1);
/// let zero = b.constant(Ty::I1, 0);
/// let (sum, c, v) = b.add_carry(r0, one, zero);
/// b.set_reg(RegId(0), sum);
/// b.set_reg(RegId(17), c);
/// b.set_reg(RegId(18), v);
/// let block = b.finish(Terminator::Jump(0x102)).unwrap();
/// assert_eq!(block.ops().len(), 8);
/// ```
#[derive(Clone, Debug)]
pub struct Builder {
    entry_pc: u32,
    /// The ops so far: the thread's scratch buffer, moved into the block by [`Builder::finish`].
    ops: Vec<Op>,
    next_val: u32,
    rules: Rules,
    /// The first violated rule.
    error: Option<VerifyError>,
}

/// What a builder works in: the op buffer and the check tables. A builder takes them from the thread's slot and
/// gives them back (empty) when it is dropped, so building a block allocates only the block's own op buffer.
#[derive(Default)]
struct Parts {
    ops: Vec<Op>,
    rules: Rules,
}

impl Scratch for Parts {
    fn recycle(&mut self) {
        scratch::recycle(&mut self.ops);
        self.rules.recycle();
    }
}

thread_local! {
    static PARTS: ScratchSlot<Parts> = Cell::default();
}

impl Builder {
    /// Starts a block at `entry_pc`; the first call must be [`Builder::instr`] with the same pc.
    #[must_use]
    pub fn new(entry_pc: u32) -> Self {
        let Parts { ops, mut rules } = scratch::take(&PARTS);
        rules.start(entry_pc);
        Self {
            entry_pc,
            ops,
            next_val: 0,
            rules,
            error: None,
        }
    }

    /// Appends `op` if `check` (the rules of its kind, at its position) passes, else records the violation (the
    /// first one only; later ops are dropped unchecked).
    #[inline]
    fn push(
        &mut self,
        op: Op,
        check: impl FnOnce(&mut Rules, usize, &Op) -> Result<(), VerifyError>,
    ) {
        if self.error.is_none() {
            let at = self.ops.len();
            let checked = if at == 0 && !matches!(op, Op::InstrStart { .. }) {
                Err(VerifyError::NoEntryInstrStart)
            } else {
                check(&mut self.rules, at, &op)
            };
            match checked {
                Ok(()) => self.ops.push(op),
                Err(e) => self.error = Some(e),
            }
        }
    }

    /// Appends an op of another block, whose builder allocated its values and labels.
    fn replay(&mut self, op: Op) {
        self.push(op, |rules, at, op| {
            rules.declare_labels(at, op).and_then(|()| rules.op(at, op))
        });
    }

    fn val(&mut self, ty: Ty) -> Val {
        let v = Val::new(self.next_val, ty);
        self.next_val = self.next_val.saturating_add(1);
        v
    }

    /// Marks the start of the guest instruction at `pc`, which costs `cycles`.
    pub fn instr(&mut self, pc: u32, cycles: u16) {
        self.push(Op::InstrStart { pc, cycles }, |r, at, _| r.instr(at, pc));
    }

    /// Reads a register.
    pub fn get_reg(&mut self, ty: Ty, reg: RegId) -> Val {
        let d = self.val(ty);
        self.push(Op::GetReg(d, reg), |r, at, _| r.get_reg(at, d, reg));
        d
    }

    /// Writes a register.
    pub fn set_reg(&mut self, reg: RegId, val: Val) {
        self.push(Op::SetReg(reg, val), |r, at, _| r.set_reg(at, reg, val));
    }

    /// A constant of type `ty` (`value` must fit the type).
    pub fn constant(&mut self, ty: Ty, value: u64) -> Val {
        let d = self.val(ty);
        self.push(Op::Const(d, value), |r, at, _| r.constant(at, d, value));
        d
    }

    /// `a op b`, typed like `a`.
    pub fn bin(&mut self, op: BinOp, a: Val, b: Val) -> Val {
        let d = self.val(a.ty());
        self.push(Op::Bin(d, op, a, b), |r, at, _| r.bin(at, op, d, [a, b]));
        d
    }

    /// `op a`, typed like `a` (for everything except the conversions).
    pub fn un(&mut self, op: UnOp, a: Val) -> Val {
        self.convert(op, a.ty(), a)
    }

    /// `op a` with result type `ty` (`ZeroExtend`, `SignExtend`, `Truncate`).
    pub fn convert(&mut self, op: UnOp, ty: Ty, a: Val) -> Val {
        let d = self.val(ty);
        self.push(Op::Un(d, op, a), |r, at, _| r.un(at, op, d, a));
        d
    }

    /// `a op b` as `I1`.
    pub fn cmp(&mut self, op: CmpOp, a: Val, b: Val) -> Val {
        let d = self.val(Ty::I1);
        self.push(Op::Cmp(d, op, a, b), |r, at, _| r.cmp(at, d, [a, b]));
        d
    }

    /// `cond ? if_true : if_false`.
    pub fn select(&mut self, cond: Val, if_true: Val, if_false: Val) -> Val {
        let d = self.val(if_true.ty());
        let vals = [cond, if_true, if_false];
        self.push(Op::Select(d, cond, if_true, if_false), |r, at, _| {
            r.select(at, d, vals)
        });
        d
    }

    /// `a + b + carry_in`; returns (sum, carry out, signed overflow).
    pub fn add_carry(&mut self, a: Val, b: Val, carry_in: Val) -> (Val, Val, Val) {
        let (res, carry, overflow) = (self.val(a.ty()), self.val(Ty::I1), self.val(Ty::I1));
        let op = Op::AddCarry {
            res,
            carry: Some(carry),
            overflow: Some(overflow),
            a,
            b,
            carry_in,
        };
        self.push(op, |r, at, _| {
            r.carry(at, [res, a, b, carry_in], [Some(carry), Some(overflow)])
        });
        (res, carry, overflow)
    }

    /// `a - b - borrow_in`; returns (difference, borrow out, signed overflow).
    pub fn sub_borrow(&mut self, a: Val, b: Val, borrow_in: Val) -> (Val, Val, Val) {
        let (res, borrow, overflow) = (self.val(a.ty()), self.val(Ty::I1), self.val(Ty::I1));
        let op = Op::SubBorrow {
            res,
            borrow: Some(borrow),
            overflow: Some(overflow),
            a,
            b,
            borrow_in,
        };
        self.push(op, |r, at, _| {
            r.carry(at, [res, a, b, borrow_in], [Some(borrow), Some(overflow)])
        });
        (res, borrow, overflow)
    }

    /// A load of `size` bytes at `addr` into a new value of type `ty`, as `load` makes it.
    fn load_op(&mut self, ty: Ty, addr: Val, size: Size, load: impl FnOnce(Val) -> Op) -> Val {
        let dst = self.val(ty);
        self.push(load(dst), |r, at, _| r.load(at, dst, addr, size));
        dst
    }

    /// Loads `size` bytes from `addr`, zero-extended to `ty`; the access kind and the unprivileged flag as
    /// [`Op::Load`] carries them.
    pub fn load(
        &mut self,
        ty: Ty,
        addr: Val,
        size: Size,
        (kind, unprivileged): (AccessKind, bool),
    ) -> Val {
        self.load_op(ty, addr, size, |dst| Op::Load {
            dst,
            addr,
            size,
            signed: false,
            kind,
            unprivileged,
        })
    }

    /// Loads `size` bytes from `addr`, sign-extended to `ty`; kind and flag as [`Builder::load`].
    pub fn load_signed(
        &mut self,
        ty: Ty,
        addr: Val,
        size: Size,
        (kind, unprivileged): (AccessKind, bool),
    ) -> Val {
        self.load_op(ty, addr, size, |dst| Op::Load {
            dst,
            addr,
            size,
            signed: true,
            kind,
            unprivileged,
        })
    }

    /// Stores the low `size` bytes of `val` at `addr`; the access kind and the unprivileged flag as
    /// [`Op::Store`] carries them.
    pub fn store(
        &mut self,
        addr: Val,
        val: Val,
        size: Size,
        (kind, unprivileged): (AccessKind, bool),
    ) {
        let op = Op::Store {
            addr,
            val,
            size,
            kind,
            unprivileged,
        };
        self.push(op, |r, at, _| r.store(at, addr, val, size));
    }

    fn helper(&mut self, dst: Option<Val>, id: HelperId, args: &[Val]) {
        let op = Op::Helper {
            dst,
            id,
            args: SmallVec::from_slice(args),
        };
        self.push(op, |r, at, _| r.helper(at, dst, args));
    }

    /// Calls a helper without a result.
    pub fn call(&mut self, id: HelperId, args: &[Val]) {
        self.helper(None, id, args);
    }

    /// Calls a helper returning a value of type `ty`.
    pub fn call_ret(&mut self, ty: Ty, id: HelperId, args: &[Val]) -> Val {
        let d = self.val(ty);
        self.helper(Some(d), id, args);
        d
    }

    /// A fresh label; place it later with [`Builder::bind`]. Past [`MAX_INDEX`] labels this records the
    /// violation (if it is the first) and returns `LabelId(MAX_INDEX)`, which no op accepts.
    pub fn label(&mut self) -> LabelId {
        self.rules.new_label(self.ops.len()).unwrap_or_else(|e| {
            self.error.get_or_insert(e);
            LabelId(MAX_INDEX)
        })
    }

    /// Skips forward to `label` if `cond` is 1.
    pub fn branch_if(&mut self, cond: Val, label: LabelId) {
        self.push(Op::BranchIf(cond, label), |r, at, _| {
            r.branch_if(at, cond, label)
        });
    }

    /// Places `label` here.
    pub fn bind(&mut self, label: LabelId) {
        self.push(Op::Label(label), |r, at, _| r.bind(at, label));
    }

    /// Ends the block with `exit`.
    ///
    /// # Errors
    /// The first violated rule (a front-end bug), in program order.
    pub fn finish(mut self, exit: Terminator) -> Result<Block, VerifyError> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.rules.finish(self.ops.len(), &exit)?;
        // The block's buffer has exactly its size; the builder's goes back to the thread's slot.
        let ops = scratch::exact(&mut self.ops);
        Ok(Block::new(self.entry_pc, ops, exit))
    }
}

impl Drop for Builder {
    fn drop(&mut self) {
        let parts = Parts {
            ops: std::mem::take(&mut self.ops),
            rules: std::mem::take(&mut self.rules),
        };
        scratch::give(&PARTS, parts);
    }
}

impl Block {
    /// Rebuilds a block from its parts through the [`Builder`]: for blocks stored elsewhere and for tests.
    /// Values and labels keep their indices (which may be sparse, below [`MAX_INDEX`](crate::MAX_INDEX)).
    ///
    /// # Errors
    /// The first violated rule, as [`Builder::finish`].
    ///
    /// ```
    /// use sim_ir::*;
    /// let mut b = Builder::new(0x100);
    /// b.instr(0x100, 1);
    /// let block = b.finish(Terminator::Jump(0x102)).unwrap();
    /// let copy = Block::replay(0x100, block.ops().to_vec(), block.exit());
    /// assert_eq!(copy, Ok(block));
    /// assert_eq!(
    ///     Block::replay(0x100, [], Terminator::Jump(0x102)),
    ///     Err(VerifyError::NoEntryInstrStart)
    /// );
    /// ```
    pub fn replay(
        entry_pc: u32,
        ops: impl IntoIterator<Item = Op>,
        exit: Terminator,
    ) -> Result<Self, VerifyError> {
        let mut b = Builder::new(entry_pc);
        for op in ops {
            b.replay(op);
        }
        b.finish(exit)
    }

    /// Checks that the block replays through the [`Builder`] unchanged: the oracle of the passes, which keep
    /// blocks well-formed by construction (test support only, with the test-only `eval` feature: the product
    /// never re-checks a block; the property tests of `sim-ir`, of the Thumb translator and the JIT's fuzz test
    /// run it after [`optimize`](crate::optimize)).
    ///
    /// # Panics
    /// If a rule is violated (a bug in the passes).
    #[cfg(any(test, feature = "eval"))]
    pub fn assert_well_formed(&self) {
        let replayed = Self::replay(self.entry_pc, self.ops.iter().cloned(), self.exit);
        assert_eq!(replayed.as_ref(), Ok(self), "a pass broke an IR rule");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_types::scratch::KEEP;

    /// `x = r0 + 1; if x == 0 { r1 = x }`, then a jump.
    fn sample() -> Result<Block, VerifyError> {
        let mut b = Builder::new(0x100);
        b.instr(0x100, 1);
        let r0 = b.get_reg(Ty::I32, RegId(0));
        let one = b.constant(Ty::I32, 1);
        let x = b.bin(BinOp::Add, r0, one);
        let zero = b.constant(Ty::I32, 0);
        let nonzero = b.cmp(CmpOp::Ne, x, zero);
        let skip = b.label();
        b.branch_if(nonzero, skip);
        b.set_reg(RegId(1), x);
        b.bind(skip);
        b.finish(Terminator::Jump(0x102))
    }

    /// A built block replays unchanged; a block broken after building (an op dropped) does not.
    #[test]
    fn built_blocks_replay_unchanged() {
        let block = sample().unwrap();
        block.assert_well_formed();
        let mut broken = block;
        broken.ops.remove(1);
        let r = std::panic::catch_unwind(|| broken.assert_well_formed());
        assert!(r.is_err());
    }

    /// The block `sample` builds on a thread that has never built one.
    fn fresh() -> Result<Block, VerifyError> {
        std::thread::Builder::new()
            .spawn(sample)
            .unwrap()
            .join()
            .unwrap()
    }

    #[test]
    fn a_builder_dropped_midway_leaves_nothing_for_the_next_block() {
        let mut b = Builder::new(0x100);
        b.instr(0x100, 1);
        let v = b.get_reg(Ty::I8, RegId(5));
        let skip = b.label();
        let c = b.cmp(CmpOp::Eq, v, v);
        b.branch_if(c, skip);
        let d = b.constant(Ty::I32, 7);
        b.set_reg(RegId(6), d);
        drop(b);
        // The open label, the register types and the values of the dropped builder do not exist for this one.
        assert_eq!(sample(), fresh());
    }

    #[test]
    fn a_violation_does_not_carry_over() {
        let mut b = Builder::new(0x100);
        b.instr(0x100, 1);
        let r0 = b.get_reg(Ty::I32, RegId(0));
        b.set_reg(RegId(1), r0);
        let _ = b.get_reg(Ty::I8, RegId(0));
        assert_eq!(
            b.finish(Terminator::Jump(0)),
            Err(VerifyError::RegType {
                at: 3,
                reg: RegId(0)
            })
        );
        assert_eq!(sample(), fresh());
    }

    #[test]
    fn builders_alive_together_are_independent() {
        let mut outer = Builder::new(0x100);
        outer.instr(0x100, 1);
        let a = outer.get_reg(Ty::I32, RegId(0));
        let inner = sample();
        outer.set_reg(RegId(1), a);
        assert_eq!(inner, fresh());
        let block = outer.finish(Terminator::Jump(0x102)).unwrap();
        assert_eq!(block.ops().len(), 3);
    }

    #[test]
    fn a_block_owns_exactly_its_ops() {
        let block = sample().unwrap();
        assert_eq!(block.ops.capacity(), block.ops.len());
    }

    #[test]
    fn a_huge_block_does_not_change_what_the_next_one_gets() {
        let mut b = Builder::new(0);
        b.instr(0, 1);
        let mut v = b.constant(Ty::I32, 1);
        for _ in 0..=KEEP {
            v = b.bin(BinOp::Add, v, v);
        }
        b.set_reg(RegId(0), v);
        assert_eq!(b.finish(Terminator::Jump(2)).unwrap().ops().len(), KEEP + 4);
        assert_eq!(sample(), fresh());
    }
}
