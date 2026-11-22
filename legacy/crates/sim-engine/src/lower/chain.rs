//! Block exits and chain sites (crates/sim-engine/README.md "Block chaining").
//!
//! A whole block at the default entry state ([`Chain`](super::Chain) given) enters its successor's block
//! directly: a tail call with the same frame, so chained blocks never grow the stack, through the successor's
//! entry cell. A cell that links no block holds the entry of the code generation's *unlinked stub*, which
//! returns the exit word the chain site passes it (the block signature's second parameter): the exit then
//! returns to the dispatcher as every other block's does, and the chain site needs no test of the cell. Without
//! a cell (an odd target, a null chunk of the table) the block returns the exit word itself; a stop request of
//! the last instruction never chains (its exit returns the constant word, or the interpreter finishes the
//! block, `stop.rs`). Direct exits load their target's cell from a
//! constant address; indirect exits find it through the entry table's two levels. No generated code is ever
//! patched: linking and unlinking only write cells. A chain site whose `Chained` site has actions (code hooks,
//! profiling.md "Code hooks") tells linked cells from unlinked ones by the stub's address, which it reads from a
//! constant slot of the entry table, and runs them only for a transition that enters a block; without actions it
//! does not test.

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, InstBuilder, Value, types};
use sim_ir::Val;

use super::{Chain, Lower, trusted};
use crate::exit::word::{self, Reason};
use crate::hooks::{Action, Actions, Site};

impl Lower<'_, '_> {
    /// Whether the block's exits may chain (the block chains).
    pub(super) const fn chains(&self) -> bool {
        self.cx.chain.is_some()
    }

    /// Exit to the constant `target`: to its member if internal (a region), else through its entry cell if the
    /// block chains, else return.
    pub(super) fn direct_exit(&mut self, target: u32) {
        if let Some(head) = self.internal(target) {
            return self.internal_edge(head);
        }
        let w = self.word(word::pack(Reason::Jump, target, 0));
        let cx = self.cx;
        let Some((chain, cell)) = cx
            .chain
            .as_ref()
            .and_then(|chain| chain.cell(target).map(|cell| (chain, cell)))
        else {
            self.b.ins().return_(&[w]);
            return;
        };
        let addr = self.host_const(cell);
        let entry = self.b.ins().load(self.cx.ptr, trusted(), addr, 0);
        self.enter(chain, entry, w);
    }

    /// Exit to the target in `v`: to the return site if it is the guarded one (a region), else through the entry
    /// table if the block chains, else return.
    pub(super) fn indirect_exit(&mut self, v: Val) {
        self.guard(v);
        let target = self.val(v);
        let x = self.b.ins().uextend(types::I64, target);
        let reason = word::pack_stop(Reason::Indirect, 0, 0, self.cost()).cast_signed();
        let w = self.b.ins().bor_imm_u(x, reason);
        let cx = self.cx;
        let Some(chain) = cx.chain.as_ref() else {
            self.b.ins().return_(&[w]);
            return;
        };
        let ret = self.cold_block();
        // Odd targets have no cell.
        let odd = self.b.ins().band_imm_u(x, 1);
        self.continue_unless(odd, ret);
        let p = self.cx.ptr;
        let x = self.b.ins().uextend(p, target);
        let chunk_index = self.b.ins().ushr_imm_u(x, 16);
        let offset = self.b.ins().ishl_imm_u(chunk_index, 3);
        let top = self.host_const(chain.table);
        let slot = self.b.ins().iadd(top, offset);
        let chunk = self.b.ins().load(p, trusted(), slot, 0);
        self.continue_unless_zero(chunk, ret);
        let halfword = self.b.ins().band_imm_u(x, 0xFFFE);
        let offset = self.b.ins().ishl_imm_u(halfword, 2);
        let cell = self.b.ins().iadd(chunk, offset);
        let entry = self.b.ins().load(p, trusted(), cell, 0);
        self.enter(chain, entry, w);
        self.b.switch_to_block(ret);
        self.b.ins().return_(&[w]);
    }

    /// Branches to `ret` if `c` is non-zero, else continues in a new block.
    fn continue_unless(&mut self, c: Value, ret: ir::Block) {
        let cont = self.b.create_block();
        self.b.ins().brif(c, ret, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Branches to `ret` if `c` is zero, else continues in a new block.
    fn continue_unless_zero(&mut self, c: Value, ret: ir::Block) {
        let cont = self.b.create_block();
        self.b.ins().brif(c, cont, &[], ret, &[]);
        self.b.switch_to_block(cont);
    }

    /// Tail-calls the function at host address `entry` (read from the cell of `target`) with the exit word `w`
    /// (what the unlinked stub returns). A `Chained` site with actions runs them if `entry` is a block: the site
    /// tells linked cells from unlinked ones by the stub's address; without actions there is no test.
    fn enter(&mut self, chain: &Chain, entry: Value, w: Value) {
        let actions = Actions::at(
            self.cx.hooks,
            Site::Chained {
                unit: self.cx.plan.unit,
            },
        );
        if !actions.is_empty() {
            let slot = self.host_const(chain.unlinked);
            let unlinked = self.b.ins().load(self.cx.ptr, trusted(), slot, 0);
            let linked = self.b.ins().icmp(IntCC::NotEqual, entry, unlinked);
            let (block, go) = (self.b.create_block(), self.b.create_block());
            self.b.ins().brif(linked, block, &[], go, &[]);
            self.b.switch_to_block(block);
            self.emit(actions.as_slice());
            self.b.ins().jump(go, &[]);
            self.b.switch_to_block(go);
        }
        let frame = self.frame;
        self.b
            .ins()
            .return_call_indirect(self.sigs.tail, entry, &[frame, w]);
    }

    /// The code of the actions hooks give at `site`.
    pub(super) fn act(&mut self, site: Site) {
        let actions = Actions::at(self.cx.hooks, site);
        self.emit(actions.as_slice());
    }

    /// The code of `actions`: one update of each cell at its address (the cell blocks are kept with the code).
    pub(super) fn emit(&mut self, actions: &[Action]) {
        self.pinned.add(actions);
        for action in actions {
            let base = self.host_const(action.cell().addr());
            let v = match *action {
                Action::Add(_, by) => {
                    let n = self.b.ins().load(types::I64, trusted(), base, 0);
                    self.b.ins().iadd_imm_u(n, by.cast_signed())
                }
                Action::Set(_, v) => self.b.ins().iconst(types::I64, v.cast_signed()),
            };
            self.b.ins().store(trusted(), v, base, 0);
        }
    }
}

impl Chain {
    /// The entry cell address of constant `target`, if it has one.
    fn cell(&self, target: u32) -> Option<usize> {
        self.cells
            .iter()
            .find(|&&(t, _)| t == target)
            .map(|&(_, cell)| cell)
    }
}
