//! Tail-less Stop (jit-memory.md "Machine bits", exit requests): a slow path that returns `Stop` (an exit request, a store
//! into the running block) ends the block after the current instruction. The fast path never tests for it and
//! no copy of the rest of the instruction is compiled:
//! - If the rest of the instruction has no effect (no register write, memory access or helper call), the
//!   site's `Stop` branch is the exit at the next instruction: the `Stop` exit there, or after the block's last
//!   instruction the terminator's word if it is a constant (a jump, trap or wait; returned, not chained).
//! - Otherwise the branch goes to the site's one cold block. Of the values the rest of the instruction (and
//!   after the last instruction the terminator) uses that are defined up to the slow op, it stores those the
//!   interpreter cannot re-read ([`Track`]: an earlier load's result, a register value the instruction
//!   overwrote) into the runtime's spill area, one after the other, and returns `Resume` with the index of its
//!   [`interp::Resume`] entry: the dispatcher copies them into their interpreter slots, completes the slow op
//!   with the result its slow path left in the frame, re-reads the other values (registers that
//!   still hold them, constants, pure ops of re-read values) and runs the rest in the block's interpreter
//!   program, with every access on the slow path, up to the `Stop` exit at the next instruction boundary
//!   (`interp::resume`). Each value used in a cold block costs compile time (about 23 k Ir, mostly regalloc;
//!   A-tailless-stop attempt 1), so the cold block carries as few as it can.

use cranelift_codegen::ir::{self, InstBuilder, types};
use sim_ir::{LabelId, Terminator, Val};

use super::{Lower, cl_ty, trusted};
use crate::exit::word::{self, Reason};
use crate::interp;
use crate::plan::PlannedReg;
use crate::runtime::frame_offsets as fo;
use sim_ir::Op;

impl Lower<'_, '_> {
    /// The block the `Stop` branch of the slow op being lowered goes to, and whether it is a `Resume` exit: an
    /// exit block, or an empty cold block that [`Self::resume_exit`] fills.
    pub(super) fn stop_target(&mut self) -> (ir::Block, bool) {
        match self.inert_exit(self.at) {
            Some(w) => (self.exit_block(w, self.rest_after()), false),
            None => (self.cold_block(), true),
        }
    }

    /// The exit word of a stop at op `at` if the rest of its instruction has no effect: the `Stop` exit at the
    /// next instruction, or after the block's last instruction the terminator's word if it is a constant.
    fn inert_exit(&self, at: usize) -> Option<u64> {
        let ops = self.block.ops();
        let end = instr_end(ops, at);
        let effect = ops[at + 1..end].iter().any(|op| {
            matches!(
                op,
                Op::SetReg(..) | Op::Load { .. } | Op::Store { .. } | Op::Helper { .. }
            )
        });
        if effect {
            return None;
        }
        if let Some(&Op::InstrStart { pc, .. }) = ops.get(end) {
            return Some(word::pack(Reason::Stop, pc, 0));
        }
        match self.block.exit() {
            Terminator::Jump(target) => Some(word::pack(Reason::Stop, target, 0)),
            Terminator::Trap(id) => Some(word::pack_stop(
                Reason::Trap,
                self.pc,
                u64::from(id.0),
                self.cost(),
            )),
            Terminator::Wait(k) => Some(word::pack(Reason::Wait, self.pc, u64::from(k.0))),
            Terminator::Branch { .. } | Terminator::Indirect(_) => None,
        }
    }

    /// Fills `block`, the `Resume` exit of the slow op being lowered: spills the values the rest of the
    /// instruction uses that the interpreter cannot re-read (zero-extended to 64 bits, as the interpreter holds
    /// them), records the exit ([`interp::Resume`]: where the program continues, what it re-reads) and returns
    /// `Resume` with the exit's index. The op's own result is not spilled: the interpreter takes it from the
    /// frame, where the slow path left it ([`Source::Result`]). No refund: the interpreter's exit refunds what
    /// it skips.
    pub(super) fn resume_exit(&mut self, block: ir::Block) {
        let at = self.at;
        self.b.switch_to_block(block);
        let Carried { spilled, reread } =
            self.track.carried(self.block.ops(), self.block.exit(), at);
        if !spilled.is_empty() {
            let spill = self.frame_load(self.cx.ptr, fo::SPILL);
            for (k, &v) in spilled.iter().enumerate() {
                let x = self.val(v);
                let x = self.widen(x, cl_ty(v.ty()), types::I64);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_possible_wrap,
                    reason = "distinct values of a block, fewer than MAX_VALUES (checked by the plan)"
                )]
                let offset = 8 * k as i32;
                self.b.ins().store(trusted(), x, spill, offset);
            }
        }
        let reread = reread.into_iter().filter_map(|(v, s)| match s {
            Source::Reg(r) => Some((v, interp::Reread::reg(v, r))),
            Source::Op(r) => Some((v, r)),
            Source::Result => None,
        });
        let exit = interp::Resume::new(self.block.ops(), at, &spilled, reread);
        let index = self.resumes.len() as u64;
        self.resumes.push(exit);
        let w = self.word(word::pack_resume(self.cx.index, index));
        self.b.ins().return_(&[w]);
    }
}

/// Index of the op that ends the instruction of op `at` of a block with `ops`: the next `InstrStart`, or the
/// number of ops.
fn instr_end<R>(ops: &[Op<R>], at: usize) -> usize {
    ops[at + 1..]
        .iter()
        .position(|op| matches!(op, Op::InstrStart { .. }))
        .map_or(ops.len(), |n| at + 1 + n)
}

/// What a `Resume` exit after a slow op hands to the interpreter: the values the rest of the op's instruction
/// (and after the block's last instruction the terminator) uses that are defined up to the op.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Carried<R = PlannedReg> {
    /// The values generated code stores in the spill area, in op order: those the interpreter cannot re-read
    /// (an earlier load's result, a register value the instruction overwrote, ...).
    pub spilled: Vec<Val>,
    /// The values the interpreter recomputes, with their source, in op order (so each after its inputs): the
    /// carried values it can re-read and the inputs of those it recomputes from an op.
    pub reread: Vec<(Val, Source<R>)>,
}

/// Where the interpreter re-reads a carried value at a resume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Source<R = PlannedReg> {
    /// The register still holds it ([`Track`]).
    Reg(R),
    /// Its op recomputes it: a `Const`, or a pure op (`Bin`, `Un`, `Cmp`, `Select`) whose inputs are re-read.
    Op(interp::Reread),
    /// It is the slow op's own result: the slow path left it in the frame, and the interpreter completes the
    /// op with it before the other re-reads ([`interp::resume`]).
    Result,
}

/// What the lowering knows at the op being lowered for [`Carried`], updated op by op ([`Track::op`]) so that a
/// `Resume` exit does not scan the block.
pub(super) struct Track<R = PlannedReg> {
    /// The registers that hold a value, and which: after its `GetReg`, or after a `SetReg` of it outside any
    /// conditional region, until the next write of the register or helper call (which may write any
    /// register). A load or store slow path leaves the registers unchanged (enforced by types:
    /// `RunEnv::access` passes only `instance_mut()`).
    held: Vec<(R, Val)>,
    /// The labels branched to and not yet bound: a `SetReg` while one is open may be skipped.
    open: Vec<LabelId>,
    /// The op defining each value, by value index (`u32::MAX`: not yet defined).
    defs: Vec<u32>,
}

impl<R> Default for Track<R> {
    fn default() -> Self {
        Self {
            held: Vec::new(),
            open: Vec::new(),
            defs: Vec::new(),
        }
    }
}

impl<R: Copy + Eq> Track<R> {
    /// Tracking for a block with `values` value indices.
    pub(super) fn new(values: usize) -> Self {
        Self {
            defs: vec![u32::MAX; values],
            ..Self::default()
        }
    }

    /// Op `at` (`op`) is lowered next; its effect counts for a `Resume` exit after it.
    pub(super) fn op(&mut self, at: usize, op: &Op<R>) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "ops per block are far below u32::MAX"
        )]
        let at = at as u32;
        op.for_each_def(|d| self.defs[d.index() as usize] = at);
        match *op {
            Op::GetReg(v, r) => self.hold(r, Some(v)),
            Op::SetReg(r, v) => self.hold(r, self.open.is_empty().then_some(v)),
            Op::Helper { .. } => self.held.clear(),
            Op::BranchIf(_, l) if !self.open.contains(&l) => self.open.push(l),
            Op::Label(l) => self.open.retain(|&o| o != l),
            _ => {}
        }
    }

    /// Records that register `r` holds `v` (`None`: an unknown value).
    fn hold(&mut self, r: R, v: Option<Val>) {
        self.held.retain(|&(h, _)| h != r);
        self.held.extend(v.map(|v| (r, v)));
    }

    /// The op defining `v`, if it is defined up to the op tracked last.
    fn def(&self, v: Val) -> Option<usize> {
        let d = self.defs[v.index() as usize];
        (d != u32::MAX).then_some(d as usize)
    }

    /// [`Carried`] of a `Resume` exit after op `at` of a block with `ops` and `exit` (`at` tracked last).
    pub(super) fn carried(&self, ops: &[Op<R>], exit: Terminator, at: usize) -> Carried<R> {
        let end = instr_end(ops, at);
        let mut used = Vec::new();
        let mut add = |v: Val| {
            if self.def(v).is_some() && !used.contains(&v) {
                used.push(v);
            }
        };
        ops[at + 1..end]
            .iter()
            .for_each(|op| op.for_each_use(&mut add));
        if end == ops.len() {
            exit.used().into_iter().for_each(add);
        }
        let mut known = Vec::new();
        ops[at].for_each_def(|d| known.push((d, Some(Source::Result))));
        let (mut spilled, mut work) = (Vec::new(), Vec::new());
        for v in used {
            match self.source(ops, v, &mut known) {
                Some(s) => work.push((v, s)),
                None => spilled.push(v),
            }
        }
        // The re-read values and the inputs of those an op recomputes (all re-read: `source`), each once.
        let mut reread: Vec<(Val, Source<R>)> = Vec::new();
        while let Some((v, s)) = work.pop() {
            if reread.iter().any(|&(r, _)| r == v) {
                continue;
            }
            reread.push((v, s));
            if let (Source::Op(_), Some(i)) = (s, self.def(v)) {
                ops[i].for_each_use(|u| work.extend(sourced(&known, u)));
            }
        }
        let order = |v: &Val| (self.def(*v), v.index());
        spilled.sort_by_key(order);
        reread.sort_by_key(|(v, _)| order(v));
        Carried { spilled, reread }
    }

    /// Where the interpreter re-reads `v` at a resume after the op tracked last, if it can; `known`: the values
    /// asked so far.
    fn source(
        &self,
        ops: &[Op<R>],
        v: Val,
        known: &mut Vec<(Val, Option<Source<R>>)>,
    ) -> Option<Source<R>> {
        if let Some(&(_, s)) = known.iter().find(|&&(k, _)| k == v) {
            return s;
        }
        let s = match self.held.iter().find(|&&(_, h)| h == v) {
            Some(&(r, _)) => Some(Source::Reg(r)),
            None => self.def(v).and_then(|i| {
                let op = &ops[i];
                let r = interp::Reread::op(op)?;
                let mut inputs = true;
                op.for_each_use(|u| inputs = inputs && self.source(ops, u, known).is_some());
                inputs.then_some(Source::Op(r))
            }),
        };
        known.push((v, s));
        s
    }
}

/// `v` with its source, if [`Track::source`] found one (`known`: its answers).
fn sourced<R: Copy>(known: &[(Val, Option<Source<R>>)], v: Val) -> Option<(Val, Source<R>)> {
    known
        .iter()
        .find_map(|&(k, s)| (k == v).then_some(s).flatten())
        .map(|s| (v, s))
}
