//! IR block → Cranelift function, with semantics identical to `sim_ir::eval` (the reference).
//!
//! Generated function: `fn(frame, exit word of the unlinked stub) -> exit word` (`tail` calling convention). Shape:
//! - Entry: unless the budget reaches past the start of the last instruction (`budget > cost of all but the
//!   last instruction`, so also `> 0`), exit `Budget` without executing anything; the dispatcher then ends
//!   the run or enters a shortened variant (engine.md "Exact budget"). Else `budget -= block cost` (cost of
//!   all instructions, never 0).
//! - The block's identity (its cache index) is a constant of its code: an argument of every slow-path call
//!   (code-write detection: a store into the running block) and part of the exit words the dispatcher
//!   decodes with the block's side data (`Budget`: the block, `ConstFault`: the block and its fault).
//! - Values: IR `I1` is a Cranelift `i8` holding 0/1; the other integer types map 1:1.
//! - `GetReg`/`SetReg` load/store the register's slot in the register block, in place (zero-extended /
//!   truncated to the register type). The block's address is a variable: loaded from the frame at entry and
//!   again after every slow-path call, which may have moved the block (core-machine.md "The run loop").
//! - Memory (`mem.rs`): constant addresses as the block's plan decided (`crate::plan`, from
//!   [`ConstTarget`](crate::ConstTarget)); otherwise the page-table fast path (`entry & mask == 0`, then
//!   `addr + entry`; no page-crossing test, jit-memory.md "Dynamic addresses") or a slow-path call.
//! - The plan validated the block (zero cost, registers, helper arguments), so lowering cannot fail.
//! - After a slow-path call: `Fault` exits at the current instruction; `Stop` exits at the next instruction
//!   boundary if the rest of the instruction has no effect, else through the site's `Resume` exit, which
//!   leaves the rest to the interpreter (`stop.rs`, tail-less Stop), so the fast path never tests for a stop
//!   request.
//! - Slow-path adapters (`adapters.rs`): a block that defines no value of float type (all of them until floating
//!   point lands) calls the int-only adapters, which preserve only the general-purpose registers; the others
//!   call the full ones.
//! - Early exits refund the cost of the instructions they skip, so the consumed cycles are exactly the costs
//!   of the instructions whose `InstrStart` was reached (as the evaluator counts them).
//! - Exits (`chain.rs`): a whole block at the default entry state tail-calls the function in its successor's
//!   entry cell (the successor's block, or the unlinked stub, which returns the exit word the block passes);
//!   otherwise, and for every other block, it returns the exit word.
#![forbid(unsafe_code)]

mod adapters;
mod arith;
mod chain;
pub(crate) mod info;
mod mem;
mod region;
mod stop;

#[cfg(test)]
mod adapter_tests;
#[cfg(test)]
mod region_tests;
#[cfg(test)]
mod stop_tests;

use std::collections::BTreeMap;

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{self, InstBuilder, MemFlagsData, Signature, Type, Value, types};
use cranelift_codegen::isa::TargetFrontendConfig;
use cranelift_frontend::{FunctionBuilder, Variable};
use sim_ir::{LabelId, Terminator, Ty, Val};

use crate::exit::word::{self, Reason};
use crate::hooks::{Actions, CodeHooks, Pinned, Site};
use crate::plan::{Plan, PlannedBlock as Block, PlannedOp as Op, PlannedReg};
use crate::runtime::frame_offsets as fo;

#[cfg(test)]
pub(crate) use region::lower_region;
pub(crate) use region::{Edge, Member, lower_into};

/// Inputs of one lowering.
pub(crate) struct LowerCx<'a> {
    /// The block's plan (instruction costs, how memory ops at constant addresses are done).
    pub plan: &'a Plan,
    /// The blocks' signature (`Runtime::signature`).
    pub signature: Signature,
    pub ptr: Type,
    pub frontend: TargetFrontendConfig,
    /// The block's identity (its index in the code cache).
    pub index: u32,
    /// Present for a block that chains (a whole block at the default entry state).
    pub chain: Option<Chain>,
    /// The engine's code hooks: what the sites of the code add (profiling.md "Code hooks").
    pub hooks: &'a dyn CodeHooks,
}

/// What a chaining block needs: the entry table and the cells of its constant exit targets.
#[derive(Clone)]
pub(crate) struct Chain {
    /// Host address of the entry table's top level (`Runtime::entry_table`).
    pub table: usize,
    /// Host address of the slot holding the entry of the unlinked stub (`Runtime::unlinked_slot`).
    pub unlinked: usize,
    /// `(target, host address of its entry cell)` for the block's halfword-aligned constant exit targets.
    pub cells: Vec<(u32, usize)>,
}

/// A lowered block.
#[cfg(test)]
pub(crate) struct Lowered {
    pub func: ir::Function,
    /// The function's `Resume` exits by payload (`stop.rs`): with one, the dispatcher needs the block's
    /// interpreter program.
    pub resumes: Vec<crate::interp::Resume>,
}

/// The inspection seam of the lowering tests (`Engine::inspect`): the function [`lower_region`] gives for the
/// single `block`, and whether it calls the int-only slow-path adapters.
pub(crate) fn inspect(block: &Block, cx: &LowerCx<'_>) -> (ir::Function, bool) {
    let mut func = ir::Function::new();
    let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
    lower_into(&mut func, &mut fctx, Member { block, cx }, &[], &[]);
    (func, adapters::int_only(block.ops()))
}

/// The lowering of a single block (a region of one member, [`lower_region`]) with the adapter choice given: the
/// int-only slow-path adapters if `int_only` (which must then be [`adapters::int_only`] of the block; tests force
/// `false`, which no block of today's IR gives).
#[cfg(test)]
fn lower_with(block: &Block, cx: &LowerCx<'_>, int_only: bool) -> Lowered {
    let mut func = ir::Function::new();
    let mut fctx = cranelift_frontend::FunctionBuilderContext::new();
    let scratch = region::Scratch {
        func: &mut func,
        fctx: &mut fctx,
    };
    let (resumes, _, _) = region::lower_members(scratch, Member { block, cx }, &[], &[], int_only);
    Lowered { func, resumes }
}

const fn cl_ty(ty: Ty) -> Type {
    match ty {
        Ty::I1 | Ty::I8 => types::I8,
        Ty::I16 => types::I16,
        Ty::I32 | Ty::F32 => types::I32,
        Ty::I64 | Ty::F64 => types::I64,
    }
}

const fn width_ty(width: u8) -> Type {
    match width {
        1 => types::I8,
        2 => types::I16,
        4 => types::I32,
        _ => types::I64,
    }
}

/// Frame and state fields (always valid, aligned pointers while the code runs).
fn trusted() -> MemFlagsData {
    MemFlagsData::trusted()
}

/// Lowering state of one block.
struct Lower<'a, 'f> {
    b: FunctionBuilder<'f>,
    cx: &'a LowerCx<'a>,
    block: &'a Block,
    frame: Value,
    /// Address of the register block (reloaded after every slow-path call).
    state: Variable,
    table: Value,
    sigs: mem::Sigs,
    /// Cranelift value per IR value index (reserved until defined; the verifier guarantees definition
    /// before use).
    vals: Vec<Value>,
    consts: BTreeMap<Val, u64>,
    labels: BTreeMap<LabelId, ir::Block>,
    /// Shared exit blocks by (exit word, budget refund), with the actions of their `EarlyExit` site (those of the
    /// member that made the exit first: a word names its member, so only callee copies of one block share one).
    exits: BTreeMap<(u64, u64), (ir::Block, Actions)>,
    /// Cost of each instruction, the index of the current one and its PC.
    costs: &'a [u64],
    instr: usize,
    pc: u32,
    /// Whether an `InstrStart` was seen.
    started: bool,
    /// Index of the op being lowered.
    at: usize,
    /// Whether slow paths are called through the int-only adapters (`adapters.rs`).
    int_only: bool,
    /// The `Resume` exits lowered so far, by payload.
    resumes: Vec<crate::interp::Resume>,
    /// What a `Resume` exit needs to know of the ops lowered so far (`stop.rs`).
    track: stop::Track,
    /// The region's edges (`region.rs`; none for a single block), the current member's position and each
    /// member's PC and head block.
    edges: &'a [Edge],
    node: usize,
    heads: Vec<(u32, ir::Block)>,
    /// In a region, the budget (charged at every member's head).
    budget: Option<Variable>,
    /// The cell blocks of the actions emitted (kept alive with the code).
    pinned: Pinned,
}

impl<'a, 'f> Lower<'a, 'f> {
    fn new(
        mut b: FunctionBuilder<'f>,
        cx: &'a LowerCx<'a>,
        block: &'a Block,
        int_only: bool,
    ) -> Self {
        let state = b.declare_var(cx.ptr);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let frame = b.block_params(entry)[0];
        let sigs = mem::Sigs::import(&mut b, &cx.signature, cx.ptr);
        Self {
            b,
            cx,
            block,
            frame,
            state,
            table: frame,
            sigs,
            vals: Vec::new(),
            consts: BTreeMap::new(),
            labels: BTreeMap::new(),
            exits: BTreeMap::new(),
            costs: &cx.plan.costs,
            instr: 0,
            pc: block.entry_pc(),
            started: false,
            at: 0,
            int_only,
            resumes: Vec::new(),
            track: stop::Track::default(),
            edges: &[],
            node: 0,
            heads: Vec::new(),
            budget: None,
            pinned: Pinned::default(),
        }
    }

    /// Budget check and charge of `budget`; the budget left. The block runs only if the budget ends inside or
    /// after its last instruction: its instruction boundary is then the first one at or after the budget end.
    /// Otherwise the `Budget` exit names the block (by its identity).
    fn charge(&mut self, budget: Value) -> Value {
        let total: u64 = self.costs.iter().sum();
        let last = self.costs.last().copied().unwrap_or(0);
        let needed = (total - last + 1).cast_signed();
        let exhausted = self
            .b
            .ins()
            .icmp_imm_s(IntCC::SignedLessThan, budget, needed);
        let body = self.b.create_block();
        let out = self.exit_block(word::pack(Reason::Budget, self.cx.index, 0), 0);
        self.b.ins().brif(exhausted, out, &[], body, &[]);
        self.b.switch_to_block(body);
        let left = self.b.ins().iadd_imm_s(budget, -total.cast_signed());
        self.b.ins().store(trusted(), left, self.frame, fo::BUDGET);
        left
    }

    /// The register-block and page-table pointers.
    fn load_state(&mut self) {
        let state = self.frame_load(self.cx.ptr, fo::STATE);
        self.b.def_var(self.state, state);
        self.table = self.frame_load(self.cx.ptr, fo::TABLE);
    }

    /// Emits the exit blocks, seals and finalizes the function; the cell blocks its actions update.
    fn finish(mut self) -> Pinned {
        for ((word, refund), (block, actions)) in std::mem::take(&mut self.exits) {
            self.b.switch_to_block(block);
            if refund > 0 {
                let budget = self.frame_load(types::I64, fo::BUDGET);
                let back = self.b.ins().iadd_imm_u(budget, refund.cast_signed());
                self.b.ins().store(trusted(), back, self.frame, fo::BUDGET);
            }
            self.emit(actions.as_slice());
            let w = self.b.ins().iconst(types::I64, word.cast_signed());
            self.b.ins().return_(&[w]);
        }
        let Self {
            mut b, cx, pinned, ..
        } = self;
        b.seal_all_blocks();
        b.finalize(cx.frontend);
        pinned
    }

    /// A shared block that adds `refund` to the budget and returns `word`; one that refunds is an `EarlyExit` site
    /// of the current member.
    fn exit_block(&mut self, word: u64, refund: u64) -> ir::Block {
        if let Some((block, _)) = self.exits.get(&(word, refund)) {
            return *block;
        }
        let block = self.b.create_block();
        self.b.set_cold_block(block);
        let actions = if refund > 0 {
            #[expect(clippy::cast_possible_truncation, reason = "exit blocks per function")]
            let exit = self.exits.len() as u32;
            let site = Site::EarlyExit {
                unit: self.cx.plan.unit,
                exit,
                skipped_cycles: refund,
            };
            Actions::at(self.cx.hooks, site)
        } else {
            Actions::default()
        };
        self.exits.insert((word, refund), (block, actions));
        block
    }

    /// A new block laid out after the hot code (slow paths, exits).
    fn cold_block(&mut self) -> ir::Block {
        let block = self.b.create_block();
        self.b.set_cold_block(block);
        block
    }

    /// Cost of the current instruction and the ones after it.
    fn rest_from(&self) -> u64 {
        self.costs[self.instr..].iter().sum()
    }

    /// Cost of the current instruction.
    fn cost(&self) -> u64 {
        self.costs[self.instr]
    }

    /// Cost of the instructions after the current one.
    fn rest_after(&self) -> u64 {
        self.rest_from() - self.costs[self.instr]
    }

    fn frame_load(&mut self, ty: Type, offset: i32) -> Value {
        self.b.ins().load(ty, trusted(), self.frame, offset)
    }

    fn val(&self, v: Val) -> Value {
        self.vals[v.index() as usize]
    }

    fn set(&mut self, v: Val, x: Value) {
        self.vals[v.index() as usize] = x;
    }

    fn iconst(&mut self, ty: Ty, x: u64) -> Value {
        self.b
            .ins()
            .iconst(cl_ty(ty), (x & ty.mask()).cast_signed())
    }

    /// One op (at index `self.at`): every IR op has its arm (no catch-all, so a new op is a compile error here).
    fn op(&mut self, op: &Op) {
        match *op {
            Op::InstrStart { pc, .. } => self.instr_start(pc),
            Op::GetReg(d, r) => self.get_reg(d, r),
            Op::SetReg(r, v) => self.set_reg(r, v),
            Op::Const(d, c) => self.const_op(d, c),
            Op::Bin(d, o, a, b) => self.bin_op(d, o, (a, b)),
            Op::Un(d, o, a) => self.un_op(d, o, a),
            Op::Cmp(d, o, a, b) => self.cmp_op(d, o, (a, b)),
            Op::Select(d, c, a, b) => self.select_op(d, c, (a, b)),
            Op::AddCarry {
                res,
                carry,
                overflow,
                a,
                b,
                carry_in: cin,
            }
            | Op::SubBorrow {
                res,
                borrow: carry,
                overflow,
                a,
                b,
                borrow_in: cin,
            } => {
                let parts = arith::CarryArith {
                    res,
                    carry,
                    overflow,
                    a,
                    b,
                    cin,
                };
                self.carry(matches!(op, Op::AddCarry { .. }), &parts);
            }
            Op::Load {
                dst,
                addr,
                size,
                signed,
                kind,
                unprivileged,
            } => self.load_op(dst, addr, mem::Acc::new(size, kind, unprivileged), signed),
            Op::Store {
                addr,
                val,
                size,
                kind,
                unprivileged,
            } => self.store(addr, val, mem::Acc::new(size, kind, unprivileged)),
            Op::Helper { dst, id, ref args } => self.helper_op(dst, id, args),
            Op::Label(l) => self.label_op(l),
            Op::BranchIf(c, l) => self.branch_if(c, l),
        }
    }

    fn const_op(&mut self, d: Val, c: u64) {
        self.consts.insert(d, c);
        let x = self.iconst(d.ty(), c);
        self.set(d, x);
    }

    fn label_op(&mut self, l: LabelId) {
        let target = self.label(l);
        self.b.ins().jump(target, &[]);
        self.b.switch_to_block(target);
    }

    fn branch_if(&mut self, c: Val, l: LabelId) {
        let target = self.label(l);
        let cont = self.b.create_block();
        let c = self.val(c);
        self.b.ins().brif(c, target, &[], cont, &[]);
        self.b.switch_to_block(cont);
    }

    /// Instruction boundary (a stop in the previous instruction exits here).
    fn instr_start(&mut self, pc: u32) {
        if self.started {
            self.instr += 1;
        }
        self.started = true;
        self.pc = pc;
    }

    fn get_reg(&mut self, d: Val, slot: PlannedReg) {
        let storage = width_ty(slot.width());
        let state = self.b.use_var(self.state);
        let raw = self
            .b
            .ins()
            .load(storage, trusted(), state, slot.offset().cast_signed());
        let v = self.fit(raw, storage, d.ty());
        self.set(d, v);
    }

    fn set_reg(&mut self, slot: PlannedReg, v: Val) {
        let x = self.val(v);
        let x = self.widen(x, cl_ty(v.ty()), width_ty(slot.width()));
        let state = self.b.use_var(self.state);
        self.b
            .ins()
            .store(trusted(), x, state, slot.offset().cast_signed());
    }

    /// The block of label `l`.
    fn label(&mut self, l: LabelId) -> ir::Block {
        *self
            .labels
            .entry(l)
            .or_insert_with(|| self.b.create_block())
    }

    /// A value of type `from` as an IR value of type `ty` (masked to the type).
    fn fit(&mut self, x: Value, from: Type, ty: Ty) -> Value {
        let x = self.narrow(x, from, cl_ty(ty));
        if ty == Ty::I1 {
            self.b.ins().band_imm_u(x, 1)
        } else {
            x
        }
    }

    /// Zero-extends `x` of type `from` to `to` (no-op unless wider).
    fn widen(&mut self, x: Value, from: Type, to: Type) -> Value {
        if to.bits() > from.bits() {
            self.b.ins().uextend(to, x)
        } else {
            x
        }
    }

    /// Truncates `x` of type `from` to `to` (no-op unless narrower).
    fn narrow(&mut self, x: Value, from: Type, to: Type) -> Value {
        if to.bits() < from.bits() {
            self.b.ins().ireduce(to, x)
        } else {
            x
        }
    }

    fn terminator(&mut self, t: Terminator) {
        let w = match t {
            Terminator::Jump(target) => return self.direct_exit(target),
            Terminator::Branch {
                cond,
                taken,
                not_taken,
            } if self.chains() => {
                let c = self.val(cond);
                let (t, n) = (self.b.create_block(), self.b.create_block());
                self.b.ins().brif(c, t, &[], n, &[]);
                self.b.switch_to_block(t);
                self.direct_exit(taken);
                self.b.switch_to_block(n);
                return self.direct_exit(not_taken);
            }
            // Without chaining, one return of the selected word (no branch).
            Terminator::Branch {
                cond,
                taken,
                not_taken,
            } => {
                let c = self.val(cond);
                let t = self.word(word::pack(Reason::Jump, taken, 0));
                let n = self.word(word::pack(Reason::Jump, not_taken, 0));
                self.b.ins().select(c, t, n)
            }
            Terminator::Indirect(v) => return self.indirect_exit(v),
            Terminator::Trap(id) => self.word(word::pack_stop(
                Reason::Trap,
                self.pc,
                u64::from(id.0),
                self.cost(),
            )),
            Terminator::Wait(k) => self.word(word::pack(Reason::Wait, self.pc, u64::from(k.0))),
        };
        self.b.ins().return_(&[w]);
    }

    fn word(&mut self, w: u64) -> Value {
        self.b.ins().iconst(types::I64, w.cast_signed())
    }
}
