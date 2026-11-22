//! Loop regions (crate docs "Loop regions"): the blocks of a region lowered into one function. A single
//! block is the region of one member without edges.
//!
//! - Each member is lowered as its single would be (its plan, its identity in every exit word and slow-path
//!   call, its `Resume` exits), into its own head block. Exits name their member, so the dispatcher decodes
//!   `Budget`, `ConstFault` and `Resume` with the member's side data unchanged.
//! - Internal edges: a member's constant exit to another member is a jump to its head. Its indirect exit with a
//!   guarded edge (a callee copy's return) compares the target with the return site's PC (a constant): equal
//!   jumps to the site's head, else the member's ordinary indirect exit (an `EXC_RETURN` value never equals a
//!   linkable PC). Internal edges are `Chained` sites of the code hooks, as chain sites are.
//! - Budget: every member checks and charges it at its head, as a single does, so a run ends at the same
//!   instruction boundary as with the singles chained; it is a variable inside the function (loaded from the frame
//!   once) and stored at every head, since slow paths and refunding exits read it from the frame.
//! - Entry: the function's entry block loads the budget, the register-block and page-table pointers and jumps to
//!   the entry member's head (an entry block has no predecessors, and a loop enters its entry again). Nothing
//!   assumes the entry is the lowest PC or that the edge back to it is backward (a rotated loop's is a
//!   fall-through). A single block charges in the entry block itself.
#![forbid(unsafe_code)]

use std::iter;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, InstBuilder, Value, types};
use cranelift_codegen::packed_option::ReservedValue;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use sim_ir::Val;

#[cfg(test)]
use super::Lowered;
use super::{Lower, LowerCx, adapters, stop};
use crate::hooks::{Pinned, Site};
use crate::interp::Resume;
use crate::plan::{PlannedBlock as Block, value_count};
use crate::runtime::frame_offsets as fo;

/// A block of a function: its IR and its lowering inputs (plan, identity, chain cells of its exits).
#[derive(Clone, Copy)]
pub(crate) struct Member<'a> {
    pub block: &'a Block,
    pub cx: &'a LowerCx<'a>,
}

/// An edge between the blocks of a region, by their positions (the entry is 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub from: usize,
    pub to: usize,
    /// A guarded return: block `from` ends with an indirect exit that returns to block `to`.
    pub guarded: bool,
}

/// Lowers the region of `entry` and the members `rest` (positions 1..) with the `edges` between them into one
/// function: the function with the entry's `Resume` exits, and those of each member of `rest`. A fresh function
/// and builder context (the compile worker reuses its own, [`lower_into`]).
#[cfg(test)]
pub(crate) fn lower_region(
    entry: Member<'_>,
    rest: &[Member<'_>],
    edges: &[Edge],
) -> (Lowered, Vec<Vec<Resume>>) {
    let mut func = ir::Function::new();
    let mut fctx = FunctionBuilderContext::new();
    let (resumes, others, _) = lower_into(&mut func, &mut fctx, entry, rest, edges);
    (Lowered { func, resumes }, others)
}

/// [`lower_region`] into `func` (empty: new or cleared) with the builder context `fctx`, which a compile worker
/// keeps across translations so that their buffers keep their capacity. Returns the entry's `Resume` exits,
/// those of each member of `rest`, and the cell blocks the code's actions update.
pub(crate) fn lower_into(
    func: &mut ir::Function,
    fctx: &mut FunctionBuilderContext,
    entry: Member<'_>,
    rest: &[Member<'_>],
    edges: &[Edge],
) -> (Vec<Resume>, Vec<Vec<Resume>>, Pinned) {
    let int_only = iter::once(&entry)
        .chain(rest)
        .all(|m| adapters::int_only(m.block.ops()));
    lower_members(Scratch { func, fctx }, entry, rest, edges, int_only)
}

/// The function and builder context a lowering fills.
pub(super) struct Scratch<'s> {
    pub(super) func: &'s mut ir::Function,
    pub(super) fctx: &'s mut FunctionBuilderContext,
}

/// [`lower_into`] with the adapter choice given: the int-only slow-path adapters if `int_only` (which must then
/// hold for every member; tests force `false`).
pub(super) fn lower_members(
    Scratch { func, fctx }: Scratch<'_>,
    entry: Member<'_>,
    rest: &[Member<'_>],
    edges: &[Edge],
    int_only: bool,
) -> (Vec<Resume>, Vec<Vec<Resume>>, Pinned) {
    let signature = &entry.cx.signature;
    func.signature.call_conv = signature.call_conv;
    func.signature.params.extend_from_slice(&signature.params);
    func.signature.returns.extend_from_slice(&signature.returns);
    let b = FunctionBuilder::new(func, fctx);
    let mut l = Lower::new(b, entry.cx, entry.block, int_only);
    l.edges = edges;
    l.preamble(rest);
    l.member(0, entry);
    let resumes = std::mem::take(&mut l.resumes);
    let others = (rest.iter().enumerate())
        .map(|(i, &m)| {
            l.member(i + 1, m);
            std::mem::take(&mut l.resumes)
        })
        .collect();
    let pinned = l.finish();
    (resumes, others, pinned)
}

impl<'a> Lower<'a, '_> {
    /// The function's entry: a single block (no other member, no edge) checks and charges the budget here and
    /// loads the pointers; a region loads the budget into its variable and the pointers, and jumps to the entry
    /// member's head. Creates the members' heads.
    fn preamble(&mut self, rest: &[Member<'_>]) {
        let budget = self.frame_load(types::I64, fo::BUDGET);
        let entry = (self.block.entry_pc(), ir::Block::reserved_value());
        self.heads.push(entry);
        if rest.is_empty() && self.edges.is_empty() {
            self.act(Site::BlockEntry {
                unit: self.cx.plan.unit,
            });
            self.charge(budget);
            self.load_state();
            return;
        }
        let var = self.b.declare_var(types::I64);
        self.b.def_var(var, budget);
        self.budget = Some(var);
        self.load_state();
        self.heads[0].1 = self.b.create_block();
        let heads = rest
            .iter()
            .map(|m| (m.block.entry_pc(), self.b.create_block()));
        let heads: Vec<_> = heads.collect();
        self.heads.extend(heads);
        self.b.ins().jump(self.heads[0].1, &[]);
    }

    /// Lowers member `m` at position `node`: at its head (in a region) the budget check and charge, then its ops
    /// and its exit.
    fn member(&mut self, node: usize, m: Member<'a>) {
        self.node = node;
        self.cx = m.cx;
        self.block = m.block;
        self.costs = &m.cx.plan.costs;
        self.vals = vec![Value::reserved_value(); value_count(m.block)];
        self.track = stop::Track::new(self.vals.len());
        self.consts.clear();
        self.labels.clear();
        (self.instr, self.pc, self.started) = (0, m.block.entry_pc(), false);
        if let Some(var) = self.budget {
            self.b.switch_to_block(self.heads[node].1);
            self.act(Site::MemberEntry {
                unit: m.cx.plan.unit,
                pc: m.block.entry_pc(),
            });
            let budget = self.b.use_var(var);
            let left = self.charge(budget);
            self.b.def_var(var, left);
        }
        for (i, op) in m.block.ops().iter().enumerate() {
            self.at = i;
            self.track.op(i, op);
            self.op(op);
        }
        self.terminator(m.block.exit());
    }

    /// The head of the member that a constant exit to `target` of the current member enters, if it is internal.
    pub(super) fn internal(&self, target: u32) -> Option<ir::Block> {
        (self.edges.iter())
            .filter(|e| e.from == self.node && !e.guarded)
            .map(|e| self.heads[e.to])
            .find(|&(pc, _)| pc == target)
            .map(|(_, head)| head)
    }

    /// An internal edge to `target`, the member at `head`: a jump, a `Chained` site.
    pub(super) fn internal_edge(&mut self, head: ir::Block) {
        self.act(Site::Chained {
            unit: self.cx.plan.unit,
        });
        self.b.ins().jump(head, &[]);
    }

    /// The guard of the current member's indirect exit to the target in `v`: if it has a guarded edge, a target
    /// equal to the return site's PC enters the site's head; lowering continues on the miss path.
    pub(super) fn guard(&mut self, v: Val) {
        let edge = (self.edges.iter()).find(|e| e.from == self.node && e.guarded);
        let Some(&(site, head)) = edge.map(|e| &self.heads[e.to]) else {
            return;
        };
        let x = self.val(v);
        let pc = self.b.ins().iconst(types::I32, i64::from(site));
        let hit = self.b.ins().icmp(IntCC::Equal, x, pc);
        let (yes, miss) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(hit, yes, &[], miss, &[]);
        self.b.switch_to_block(yes);
        self.internal_edge(head);
        self.b.switch_to_block(miss);
    }
}
