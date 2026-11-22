//! Block-local optimization passes.
//!
//! Each pass keeps a block well-formed and preserves its observable
//! behavior: exit, register and memory state, helper calls, and the state at every
//! point where the block can stop early.
//!
//! Early-stop points are memory accesses, helper calls (both may fault), the start of the instruction after
//! one with a memory access or helper call (either may request that the block end after its instruction) and
//! the terminator; at those points every register write that precedes them in program order is kept. The JIT
//! must not stop a block at any other `InstrStart` when these passes have run (breakpoints and
//! single-stepping use one-instruction blocks instead, engine.md).

use std::cell::Cell;

use sim_types::scratch::{self, Scratch, ScratchSlot};
use sim_types::{AccessKind, RegId, Size};

use crate::op::{Block, Op};
use crate::semantics;
use crate::types::{Ty, Val};

/// The work areas of the passes, per thread (see [`sim_types::scratch`]): a pass allocates nothing.
#[derive(Default)]
struct Work {
    /// Per value slot: the constant it was defined as, if any.
    consts: Vec<Option<u64>>,
    /// Per value slot: whether a kept op uses it.
    live: Vec<bool>,
    /// Per op: whether it is an `InstrStart` where the block may stop (see [`stops_after`]).
    stops: Vec<bool>,
    /// Per op: whether it is kept.
    keep: Vec<bool>,
    overwritten: RegSet,
}

impl Scratch for Work {
    fn recycle(&mut self) {
        scratch::recycle(&mut self.consts);
        scratch::recycle(&mut self.live);
        scratch::recycle(&mut self.stops);
        scratch::recycle(&mut self.keep);
        self.overwritten.recycle();
    }
}

thread_local! {
    static WORK: ScratchSlot<Work> = Cell::default();
}

/// A set of registers with constant-time `clear` (the registers written since the last point where the block
/// may stop).
#[derive(Default)]
struct RegSet {
    member: Vec<bool>,
    /// The registers set since the last `clear`, possibly with repeats (a removed register that was set again).
    set: Vec<RegId>,
}

impl RegSet {
    /// Adds `reg`; whether it was not in the set.
    fn insert(&mut self, reg: RegId) -> bool {
        let i = usize::from(reg.0);
        if self.member.len() <= i {
            self.member.resize(i + 1, false);
        }
        let new = !self.member[i];
        if new {
            self.member[i] = true;
            self.set.push(reg);
        }
        new
    }

    fn remove(&mut self, reg: RegId) {
        if let Some(m) = self.member.get_mut(usize::from(reg.0)) {
            *m = false;
        }
    }

    fn clear(&mut self) {
        for reg in self.set.drain(..) {
            self.member[usize::from(reg.0)] = false;
        }
    }

    fn recycle(&mut self) {
        scratch::recycle(&mut self.set);
        scratch::recycle(&mut self.member);
    }
}

/// Runs [`fold_constants`] then [`eliminate_dead`].
///
/// ```
/// use sim_ir::*;
/// let mut b = Builder::new(0);
/// b.instr(0, 1);
/// let x = b.constant(Ty::I32, 2);
/// let y = b.bin(BinOp::Mul, x, x);
/// let unused = b.cmp(CmpOp::Eq, y, x);
/// b.set_reg(RegId(0), y);
/// let mut block = b.finish(Terminator::Jump(4)).unwrap();
/// optimize(&mut block);
/// assert_eq!(block.ops()[1], Op::Const(y, 4));
/// assert_eq!(block.ops().len(), 3);
/// # let _ = unused;
/// ```
pub fn optimize(block: &mut Block) {
    optimize_reading(block, &mut |_, _| None);
}

/// [`optimize`] that also replaces a `Data` load at a constant address by a `Const` when `read` returns the value
/// memory holds there.
///
/// `read(address, size)` gives the little-endian value of the `size` bytes; the caller guarantees that
/// the block may depend on that value. `read` is called once per such load, in program order; a load it answers with
/// `None` stays. A removed load is no longer an early-stop point.
pub fn optimize_reading(block: &mut Block, read: &mut dyn FnMut(u32, Size) -> Option<u32>) {
    scratch::with(&WORK, |work| work.fold_constants(block, read));
    eliminate_dead(block);
}

/// Replaces `Bin`, `Un` and `Cmp` ops whose operands are all constants by `Const` with the folded value.
/// The defined value stays the same, so uses are unaffected.
pub fn fold_constants(block: &mut Block) {
    scratch::with(&WORK, |work| work.fold_constants(block, &mut |_, _| None));
}

impl Work {
    #[expect(clippy::cast_possible_truncation, reason = "an I32 address constant")]
    fn fold_constants(
        &mut self,
        block: &mut Block,
        read: &mut dyn FnMut(u32, Size) -> Option<u32>,
    ) {
        let consts = &mut self.consts;
        let get = |consts: &[Option<u64>], v: Val| consts.get(v.slot()).copied().flatten();
        for op in &mut block.ops {
            let folded = match op {
                Op::Bin(d, o, a, b) => get(consts, *a)
                    .zip(get(consts, *b))
                    .map(|(x, y)| (*d, semantics::bin(*o, a.ty(), x, y))),
                Op::Cmp(d, o, a, b) => get(consts, *a)
                    .zip(get(consts, *b))
                    .map(|(x, y)| (*d, semantics::cmp(*o, a.ty(), x, y))),
                Op::Un(d, o, a) => {
                    get(consts, *a).map(|x| (*d, semantics::un(*o, a.ty(), d.ty(), x)))
                }
                Op::Load {
                    dst,
                    addr,
                    size,
                    signed,
                    kind: AccessKind::Data,
                    unprivileged: false,
                } => get(consts, *addr)
                    .and_then(|a| read(a as u32, *size))
                    .map(|raw| (*dst, loaded(raw, *size, *signed, dst.ty()))),
                _ => None,
            };
            if let Some((d, c)) = folded {
                *op = Op::Const(d, c);
            }
            if let Op::Const(d, c) = op {
                define(consts, *d, *c);
            }
        }
    }
}

/// The value of a load that read `raw`: its low `size` bits, zero- or sign-extended to `ty`.
fn loaded(raw: u32, size: Size, signed: bool, ty: Ty) -> u64 {
    let value = u64::from(raw) & (u64::MAX >> (64 - size.bits()));
    let extended = if signed {
        semantics::sign_extend(value, size.bits()).cast_unsigned()
    } else {
        value
    };
    extended & ty.mask()
}

/// Notes that `d` holds the constant `c`.
fn define(consts: &mut Vec<Option<u64>>, d: Val, c: u64) {
    if consts.len() <= d.slot() {
        consts.resize(d.slot() + 1, None);
    }
    consts[d.slot()] = Some(c);
}

fn mark(live: &mut Vec<bool>, v: Val) {
    if live.len() <= v.slot() {
        live.resize(v.slot() + 1, false);
    }
    live[v.slot()] = true;
}

/// Whether `op` may stop the block (memory access or helper call).
const fn may_stop(op: &Op) -> bool {
    matches!(op, Op::Load { .. } | Op::Store { .. } | Op::Helper { .. })
}

/// For each op, whether it is an `InstrStart` that follows an instruction with a memory access or helper
/// call: a block may stop there (the access requested that the block end after its instruction).
fn stops_after(ops: &[Op], stops: &mut Vec<bool>) {
    let mut stoppable = false;
    stops.clear();
    stops.extend(ops.iter().map(|op| {
        let here = matches!(op, Op::InstrStart { .. }) && stoppable;
        if matches!(op, Op::InstrStart { .. }) {
            stoppable = false;
        }
        stoppable |= may_stop(op);
        here
    }));
}

/// Removes pure ops whose results are unused (including dead flag outputs of `AddCarry`/`SubBorrow`).
///
/// It also removes a `SetReg` overwritten by a later `SetReg` of the same register when nothing in between reads the
/// register, branches (`BranchIf`), accesses memory or calls a helper, and when no instruction start follows a memory
/// access or helper call in between.
/// Reads that are themselves removed do not count.
pub fn eliminate_dead(block: &mut Block) {
    scratch::with(&WORK, |work| work.eliminate_dead(block));
}

impl Work {
    fn eliminate_dead(&mut self, block: &mut Block) {
        let Self {
            live,
            stops,
            keep,
            overwritten,
            ..
        } = self;
        if let Some(v) = block.exit.used() {
            mark(live, v);
        }
        stops_after(&block.ops, stops);
        keep.clear();
        keep.resize(block.ops.len(), false);
        for ((op, stop), keep) in block.ops.iter_mut().zip(&*stops).zip(&mut *keep).rev() {
            if *stop {
                overwritten.clear();
            }
            *keep = keeps(op, live, overwritten);
            if *keep {
                op.for_each_use(|v| mark(live, v));
            }
        }
        let mut at = 0;
        block.ops.retain(|_| {
            at += 1;
            keep[at - 1]
        });
    }
}

/// Whether `op` stays; dead flag outputs of a carry op are dropped from it either way. Walking backwards, `live`
/// holds the values the ops kept so far use, `overwritten` the registers written later with no read or stop
/// point in between.
fn keeps(op: &mut Op, live: &[bool], overwritten: &mut RegSet) -> bool {
    let is_live = |v: Val| live.get(v.slot()).copied().unwrap_or(false);
    match op {
        Op::SetReg(reg, _) => overwritten.insert(*reg),
        Op::GetReg(d, reg) => {
            let read = is_live(*d);
            if read {
                overwritten.remove(*reg);
            }
            read
        }
        Op::Const(d, _) | Op::Bin(d, ..) | Op::Un(d, ..) | Op::Cmp(d, ..) | Op::Select(d, ..) => {
            is_live(*d)
        }
        Op::AddCarry {
            res,
            carry: c,
            overflow: o,
            ..
        }
        | Op::SubBorrow {
            res,
            borrow: c,
            overflow: o,
            ..
        } => {
            c.take_if(|c| !is_live(*c));
            o.take_if(|o| !is_live(*o));
            is_live(*res) || c.is_some() || o.is_some()
        }
        Op::Load { .. } | Op::Store { .. } | Op::Helper { .. } | Op::BranchIf(..) => {
            overwritten.clear();
            true
        }
        Op::InstrStart { .. } | Op::Label(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BinOp, Builder, Terminator};

    #[test]
    fn a_register_set_forgets_everything_at_clear() {
        let mut set = RegSet::default();
        assert!(set.insert(RegId(3)));
        assert!(!set.insert(RegId(3)));
        set.remove(RegId(3));
        set.remove(RegId(900));
        assert!(set.insert(RegId(3)));
        assert!(set.insert(RegId(40)));
        set.clear();
        assert!(set.insert(RegId(3)) && set.insert(RegId(40)));
        set.clear();
        set.recycle();
        assert!(set.insert(RegId(3)));
    }

    #[test]
    fn a_kept_optimized_block_owns_exactly_its_ops() {
        let mut b = Builder::new(0);
        b.instr(0, 1);
        let x = b.constant(Ty::I32, 2);
        let dead = b.bin(BinOp::Mul, x, x);
        let y = b.bin(BinOp::Add, x, x);
        b.set_reg(RegId(0), y);
        let mut block = b.finish(Terminator::Jump(4)).unwrap();
        optimize(&mut block);
        assert_eq!(block.ops.len(), 3);
        assert!(block.ops.capacity() > 3, "the passes keep the buffer");
        block.shrink_to_fit();
        assert_eq!(block.ops.capacity(), 3);
        let _ = dead;
    }

    /// A block loading at constant addresses: a word, a signed byte, then a word at the address the first one
    /// held, and a load of another kind and one at a computed address.
    fn loads() -> Block {
        let mut b = Builder::new(0);
        b.instr(0, 1);
        let base = b.constant(Ty::I32, 0x100);
        let pointer = b.load(Ty::I32, base, Size::Word, (AccessKind::Data, false));
        let byte = b.load_signed(Ty::I32, base, Size::Byte, (AccessKind::Data, false));
        let target = b.load(Ty::I32, pointer, Size::Word, (AccessKind::Data, false));
        let stacked = b.load(Ty::I32, base, Size::Word, (AccessKind::Stack, false));
        let sum = b.bin(BinOp::Add, target, byte);
        let sum = b.bin(BinOp::Add, sum, stacked);
        b.set_reg(RegId(0), sum);
        b.finish(Terminator::Jump(4)).unwrap()
    }

    #[test]
    fn data_loads_at_constant_addresses_fold_to_what_the_reader_returns() {
        let mut block = loads();
        let mut asked = Vec::new();
        optimize_reading(&mut block, &mut |addr, size| {
            asked.push((addr, size));
            Some(if addr == 0x100 { 0x2000_00F0 } else { 7 })
        });
        // The reader is asked in program order, also for the address a folded load produced, and not for the
        // stack load; the signed byte is extended from its low 8 bits.
        assert_eq!(
            asked,
            [
                (0x100, Size::Word),
                (0x100, Size::Byte),
                (0x2000_00F0, Size::Word)
            ]
        );
        assert!(
            !block.ops.iter().any(|op| matches!(
                op,
                Op::Load {
                    kind: AccessKind::Data,
                    unprivileged: false,
                    ..
                }
            )),
            "{:?}",
            block.ops
        );
        assert!(block.ops.iter().any(|op| matches!(
            op,
            Op::Load {
                kind: AccessKind::Stack,
                unprivileged: false,
                ..
            }
        )));
    }

    #[test]
    fn a_signed_byte_is_sign_extended_to_the_type_of_the_load() {
        let mut b = Builder::new(0);
        b.instr(0, 1);
        let base = b.constant(Ty::I32, 0x100);
        let byte = b.load_signed(Ty::I32, base, Size::Byte, (AccessKind::Data, false));
        b.set_reg(RegId(0), byte);
        let mut block = b.finish(Terminator::Jump(4)).unwrap();
        optimize_reading(&mut block, &mut |_, _| Some(0x1_80));
        assert!(
            block.ops.contains(&Op::Const(byte, 0xFFFF_FF80)),
            "{:?}",
            block.ops
        );
    }

    #[test]
    fn loads_the_reader_does_not_know_stay() {
        let mut block = loads();
        optimize_reading(&mut block, &mut |_, _| None);
        let mut plain = loads();
        optimize(&mut plain);
        assert_eq!(block.ops, plain.ops);
        assert_eq!(
            block
                .ops
                .iter()
                .filter(|op| matches!(op, Op::Load { .. }))
                .count(),
            4
        );
    }
}
