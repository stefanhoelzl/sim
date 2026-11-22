//! Region lowering (`region.rs`): each member keeps its own `Resume` exits, numbered as in its single.
#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use sim_ir::{AccessKind, Block, Builder, RegId, Terminator, Ty};
use sim_types::Size;

use super::{Edge, LowerCx, Member, lower_region};
use crate::plan::{Plan, PlanCx, plan};

use crate::hooks::{Action, Actions, CellBlock, CodeHooks, Site, Unit};
use crate::runtime::Runtime;
use crate::tests::{Plain, r0_layout};

const A: u32 = 0x0800_0000;
const B: u32 = 0x0800_0010;

/// Block `pc`: with `slow`, a load through a register address (a slow path) whose instruction then writes a
/// register (a `Resume` exit after a stop request); then a jump to `next`.
fn block(pc: u32, slow: bool, next: u32) -> Block {
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    if slow {
        let addr = b.get_reg(Ty::I32, RegId(0));
        let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
        b.set_reg(RegId(0), v);
    }
    b.finish(Terminator::Jump(next)).unwrap()
}

fn plan_of(rt: &Runtime, block: Block) -> (Plan, crate::plan::PlannedBlock) {
    let layout = r0_layout();
    let cx = PlanCx {
        layout: &layout,
        mem: rt.memory(),
        sticky: &BTreeSet::new(),
        env: &Plain(0),
        specialize: true,
        images: true,
    };
    let p = plan(block, &cx).unwrap();
    (p.plan, p.block)
}

/// A member's `Resume` exits are its own (the payload indexes its single's list): the entry has none here, the
/// second member the one of its slow load, as its single.
#[test]
fn every_member_keeps_its_own_resume_exits() {
    let rt = Runtime::new();
    let ((pa, a), (pb, b)) = (
        plan_of(&rt, block(A, false, B)),
        plan_of(&rt, block(B, true, A)),
    );
    let cx = |plan, index| LowerCx {
        plan,
        signature: rt.signature(),
        ptr: rt.isa().pointer_type(),
        frontend: rt.isa().frontend_config(),
        index,
        chain: None,
        hooks: &crate::NoHooks,
    };
    let (ca, cb) = (cx(&pa, 0), cx(&pb, 1));
    let edges = [
        Edge {
            from: 0,
            to: 1,
            guarded: false,
        },
        Edge {
            from: 1,
            to: 0,
            guarded: false,
        },
    ];
    let members = [Member { block: &b, cx: &cb }];
    let (entry, others) = lower_region(Member { block: &a, cx: &ca }, &members, &edges);
    assert_eq!(entry.resumes, []);
    assert_eq!(others, [lower_region(members[0], &[], &[]).0.resumes]);
    assert_eq!(others[0].len(), 1);
}

/// Instructions of `func`.
fn insts(func: &cranelift_codegen::ir::Function) -> usize {
    func.layout
        .blocks()
        .map(|b| func.layout.block_insts(b).count())
        .sum()
}

/// Code hooks that add 1 to a cell at the entry and fast-access sites and set it to the PC at a slow call.
struct Acting(std::sync::Arc<CellBlock>);

impl CodeHooks for Acting {
    fn at(&self, site: Site, out: &mut Actions) {
        let cell = CellBlock::cell(&self.0, 0);
        out.extend(cell.map(|cell| match site {
            Site::SlowCall { pc, .. } => Action::Set(cell, u64::from(pc)),
            _ => Action::Add(cell, 1),
        }));
    }

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// PROF1-26-region-sites: the actions of a member's sites add, to its block's code, the entry action at the block's
/// head, one action per fast access (a load-add-store with the cell's address as a constant) and the PC store before
/// each slow-path call (the address, the PC, a store, profiling.md "Roots"); a member whose hooks give no actions
/// lowers as it always did.
#[test]
fn actions_add_only_their_code() {
    /// Instructions of one `Add`: constant address, load, constant 1, add, store.
    const COUNT: usize = 5;
    /// Instructions of the PC store (`Set`): the constant address, the PC and the store.
    const PC: usize = 3;
    let rt = Runtime::new();
    let acting = Acting(CellBlock::new(1));
    let (a, b) = (block(A, false, B), block(B, true, A));
    let lower = |acts: [bool; 2], region: bool| {
        let ((pa, a), (pb, b)) = (plan_of(&rt, a.clone()), plan_of(&rt, b.clone()));
        let hooks = |on: bool| -> &dyn CodeHooks { if on { &acting } else { &crate::NoHooks } };
        let cx = |plan, index, on| LowerCx {
            plan,
            signature: rt.signature(),
            ptr: rt.isa().pointer_type(),
            frontend: rt.isa().frontend_config(),
            index,
            chain: None,
            hooks: hooks(on),
        };
        let (ca, cb) = (cx(&pa, 0, acts[0]), cx(&pb, 1, acts[1]));
        let edge = |from, to| Edge {
            from,
            to,
            guarded: false,
        };
        let members = [Member { block: &b, cx: &cb }];
        let edges = [edge(0, 1), edge(1, 0)];
        let (entry, rest, edges) = if region {
            (Member { block: &a, cx: &ca }, &members[..], &edges[..])
        } else {
            (members[0], &members[..0], &edges[..0])
        };
        lower_region(entry, rest, edges).0.func
    };
    // A single block: one entry action and one fast load.
    let (off, on) = (lower([false, false], false), lower([false, true], false));
    assert_eq!(insts(&on), insts(&off) + 2 * COUNT + PC);
    // A region acts at each member whose hooks act, at its head; the internal edges are `Chained` sites.
    let (off, on) = (lower([false, false], true), lower([true, true], true));
    assert_eq!(insts(&on), insts(&off) + 3 * COUNT + PC + 2 * COUNT);
    let one = lower([false, true], true);
    assert_eq!(insts(&one), insts(&off) + 2 * COUNT + PC + COUNT);
}
