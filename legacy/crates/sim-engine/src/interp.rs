//! The interpreter (specs/architecture/execution.md "Interpreted and compiled blocks"): executes a well-formed, optimized block
//! from a [`Program`], a flat array of instructions precompiled when the block's IR is built, with value slots,
//! register offsets, masks, slow-path info words and branch targets resolved then. Its semantics are those of
//! the lowering, and so of the reference evaluator `sim_ir::eval`. It shares with generated code, as code: the
//! block's plan (validation, instruction costs, the path of every memory op at a constant address, the
//! `ConstFault` table), the page test of the fast path (`runtime::slow_mask` against the page-table entry), the
//! slow paths (the JIT's `Handler`, called directly) with their access times (the slow-path info words), and the
//! exit word the dispatcher decodes. Like generated code it charges the block's cost at entry (or returns
//! `Budget` without running), refunds the cost of the instructions an early exit skips, ends the block after an
//! instruction whose slow path asked to stop, and does every access of the rest of that instruction through
//! the slow path. Generated code leaves that rest to the interpreter (tail-less Stop): a slow-call site whose
//! rest has an effect returns `Resume` with the values the rest uses that it cannot re-read in the value slots,
//! and [`resume`] re-reads the others ([`Reread`]) and runs the block's program from the op after the site in
//! that stop state.
#![forbid(unsafe_code)]

use std::cell::Cell;

use sim_ir::{BinOp, CmpOp, HelperId, Terminator, Ty, UnOp, Val, semantics};
use sim_types::scratch::{self, Scratch, ScratchSlot};
use sim_types::{AccessKind, Size};

use crate::env::Env;
use crate::exit::word::{self, Reason};
use crate::handler::Handler;
use crate::hooks::{Action, Actions, CodeHooks, Site, SlowCall};
use crate::lower::info;
use crate::plan::{MAX_VALUES, Path, Plan, PlannedBlock as Block, PlannedOp as Op, PlannedReg};
use crate::runtime::{Callbacks, Reply, Runtime, Status, ZeroedSlice, slow_mask};

/// A value slot: the value's index (the plan checked that it is below [`SINK`]).
type Slot = u16;

/// Number of value slots: one per possible value index and the sink.
const SLOTS: usize = MAX_VALUES + 1;

/// The slot that takes the flags no op reads and the results of helper calls without one.
#[expect(clippy::cast_possible_truncation, reason = "MAX_VALUES is u16::MAX")]
const SINK: Slot = MAX_VALUES as Slot;

/// One precompiled operation.
#[derive(Clone, Copy, Debug)]
enum Inst {
    /// Start of instruction `k`: a stop request of the previous instruction exits here.
    Start(u32),
    /// `d = register` from a 4-byte slot into an `I32`.
    Get32 {
        d: Slot,
        off: u32,
    },
    /// `d = register` (`width` bytes, masked to `ty`).
    Get {
        d: Slot,
        off: u32,
        width: u8,
        ty: Ty,
    },
    /// `register = v` into a 4-byte slot.
    Set32 {
        v: Slot,
        off: u32,
    },
    /// `register = v` (`width` bytes).
    Set {
        v: Slot,
        off: u32,
        width: u8,
    },
    Const {
        d: Slot,
        c: u64,
    },
    Add32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Sub32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Mul32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Shl32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    LShr32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    AShr32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    RotR32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    And {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Or {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Xor {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Bin {
        op: BinOp,
        ty: Ty,
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Not {
        d: Slot,
        a: Slot,
        ty: Ty,
    },
    Zext {
        d: Slot,
        a: Slot,
    },
    Trunc {
        d: Slot,
        a: Slot,
        ty: Ty,
    },
    Sext {
        d: Slot,
        a: Slot,
        from: Ty,
        to: Ty,
    },
    Un {
        op: UnOp,
        from: Ty,
        to: Ty,
        d: Slot,
        a: Slot,
    },
    Eq {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Ne {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    LtU {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    LeU {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    GtU {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    GeU {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Lt32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Le32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Gt32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Ge32 {
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Cmp {
        op: CmpOp,
        ty: Ty,
        d: Slot,
        a: Slot,
        b: Slot,
    },
    Select {
        d: Slot,
        c: Slot,
        a: Slot,
        b: Slot,
    },
    /// `I32` `AddCarry` (unread flags go to [`SINK`]).
    AddC32 {
        res: Slot,
        carry: Slot,
        ovf: Slot,
        a: Slot,
        b: Slot,
        cin: Slot,
    },
    /// `I32` `SubBorrow`.
    SubB32 {
        res: Slot,
        borrow: Slot,
        ovf: Slot,
        a: Slot,
        b: Slot,
        bin: Slot,
    },
    /// `AddCarry` (`add`) or `SubBorrow` of another type.
    Carry {
        add: bool,
        ty: Ty,
        res: Slot,
        carry: Slot,
        ovf: Slot,
        a: Slot,
        b: Slot,
        cin: Slot,
    },
    /// A load described by memory op `m`.
    Load {
        d: Slot,
        a: Slot,
        m: u32,
    },
    /// A store described by memory op `m`.
    Store {
        a: Slot,
        v: Slot,
        m: u32,
    },
    /// [`Inst::Load`] whose memory op has actions of the code hooks (its fast path, its slow call): `m` indexes the
    /// program's `mem_acts`, whose entry names the memory op.
    LoadActs {
        d: Slot,
        a: Slot,
        m: u32,
    },
    /// [`Inst::Store`] whose memory op has actions of the code hooks (`m` as for [`Inst::LoadActs`]).
    StoreActs {
        a: Slot,
        v: Slot,
        m: u32,
    },
    /// An access at a constant unmapped address: `ConstFault` exit with this index of the fault table.
    Fail(u32),
    /// A helper call described by helper op `m` (no result: `d` is [`SINK`]).
    Helper {
        d: Slot,
        m: u32,
    },
    /// [`Inst::Helper`] whose call has actions of the code hooks.
    HelperActs {
        d: Slot,
        m: u32,
    },
    /// `BranchIf`: continue at op `to` if `c` is 1.
    Branch {
        c: Slot,
        to: u32,
    },
}

/// How a load or store tries the fast path.
#[derive(Clone, Copy, Debug)]
enum Fast {
    /// The page test of the access's address (computed at run time).
    Generic,
    /// The page test with this precomputed mask (constant addresses; 0 for a baked load).
    Masked(usize),
    /// Always the slow path (MMIO, flash stores).
    Never,
}

/// A load or store.
#[derive(Clone, Copy, Debug)]
struct MemOp {
    size: Size,
    fast: Fast,
    /// Slow-path info word (access, time).
    info: u64,
    /// Loads: sign-extend into `ty` (the destination type) instead of zero-extend.
    signed: bool,
    ty: Ty,
}

/// A memory op with actions of the code hooks: `mems[op]` of the program, the actions of its fast path and of its slow
/// call (`FastAccess` and `SlowCall` sites). Only such ops have one, so a program without actions is as large as one
/// built without hooks.
#[derive(Clone, Copy, Debug)]
struct MemActs {
    op: u32,
    fast: Acts,
    slow: Acts,
}

/// The actions of a site: `acts[first .. first + count]` of the program.
#[derive(Clone, Copy, Debug, Default)]
struct Acts {
    first: u32,
    count: u32,
}

impl Acts {
    const fn is_empty(self) -> bool {
        self.count == 0
    }
}

/// A helper call.
#[derive(Clone, Copy, Debug)]
struct HelperOp {
    /// Its arguments: `args[first .. first + count]` of the program.
    first: u32,
    count: u8,
    /// Slow-path info word (helper id, time).
    info: u64,
    /// The result type (`I64` without a result).
    ty: Ty,
    /// The actions of the call (code hooks, `SlowCall` site).
    acts: Acts,
}

/// How a block exits after its last instruction.
#[derive(Clone, Copy, Debug)]
enum End {
    Jump(u32),
    Branch {
        c: Slot,
        taken: u32,
        not_taken: u32,
    },
    /// An indirect branch of the block's last instruction, which costs `u64` cycles.
    Indirect(Slot, u64),
    /// A `Trap` or `Wait` exit word.
    Word(u64),
}

/// A precompiled block.
pub(crate) struct Program {
    insts: Box<[Inst]>,
    mems: Box<[MemOp]>,
    helpers: Box<[HelperOp]>,
    args: Box<[Slot]>,
    end: End,
    /// The PC of each instruction.
    pcs: Box<[u32]>,
    /// The cost of the instructions after each instruction (refund of an exit there); instruction `k` costs
    /// `rest[k - 1] - rest[k]` (`total - rest[0]` for the first).
    rest: Box<[u64]>,
    /// The block's cost, charged at entry.
    total: u64,
    /// The budget the block needs to run (more than the cost of all but its last instruction).
    needed: i64,
    /// The actions of the code hooks at the program's sites (`Acts` index them); none without hooks that act.
    acts: Box<[Action]>,
    /// The memory ops with actions ([`Inst::LoadActs`], [`Inst::StoreActs`] index it).
    mem_acts: Box<[MemActs]>,
    /// The block's identity (its cache index).
    index: u32,
}

/// The slot of `v` (below [`SINK`], checked by the plan).
#[expect(
    clippy::cast_possible_truncation,
    reason = "invariant: the plan checked that value indices are below SINK"
)]
const fn slot(v: Val) -> Slot {
    v.index() as Slot
}

fn opt(v: Option<Val>) -> Slot {
    v.map_or(SINK, slot)
}

/// The index in the program of a block with `ops` of the instruction after op `at`: a program has one
/// instruction per op except labels ([`Compiler::op`]). Where [`resume`] continues after a `Resume` exit at
/// op `at`.
pub(crate) fn resume_point(ops: &[Op], at: usize) -> usize {
    ops[..=at]
        .iter()
        .filter(|op| !matches!(op, Op::Label(_)))
        .count()
}

/// What a compiled block keeps for its `Resume` exits (tail-less Stop): its interpreter program, and each exit by
/// its payload.
pub(crate) struct Kept {
    pub(crate) program: Box<Program>,
    pub(crate) exits: Box<[Resume]>,
}

impl Kept {
    /// What a compiled block with `Resume` exits `exits` keeps: nothing without one, else its program
    /// (`program`, made only then) and the exits.
    pub(crate) fn of(
        exits: Vec<Resume>,
        program: impl FnOnce() -> Box<Program>,
    ) -> Option<Box<Self>> {
        (!exits.is_empty()).then(|| Box::new(Self::new(program(), exits)))
    }

    /// What a compiled block with the `Resume` exits `exits` (at least one) keeps: its program and the exits.
    pub(crate) fn new(program: Box<Program>, exits: Vec<Resume>) -> Self {
        Self {
            program,
            exits: exits.into(),
        }
    }
}

/// A `Resume` exit of generated code: the program instruction [`resume`] continues at, the slots of the values
/// the code spilled (the `k`-th at index `k` of the runtime's spill area, `Runtime::spilled`), and the values
/// the rest of the instruction uses that the code did not spill because the interpreter can re-read them, in an
/// order where each comes after its inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Resume {
    pub(crate) next: usize,
    pub(crate) spilled: Box<[Slot]>,
    pub(crate) reread: Box<[(Slot, Reread)]>,
}

/// How [`resume`] re-reads a value into its slot: from a register that still holds it, or by recomputing a
/// constant or pure op (`sim_ir::semantics`, as the interpreter's own instructions do) from re-read inputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reread {
    /// The register of `width` bytes at `off`, masked to `ty` (as `GetReg`).
    Reg {
        off: u32,
        width: u8,
        ty: Ty,
    },
    Const(u64),
    /// `op` on values of `ty`.
    Bin(BinOp, Ty, Slot, Slot),
    /// `op` from `.1` to `.2`.
    Un(UnOp, Ty, Ty, Slot),
    Cmp(CmpOp, Ty, Slot, Slot),
    Select(Slot, Slot, Slot),
}

impl Reread {
    /// The re-read of value `v` from register `slot`, which holds it.
    pub(crate) const fn reg(v: Val, slot: PlannedReg) -> Self {
        Self::Reg {
            off: slot.offset(),
            width: slot.width(),
            ty: v.ty(),
        }
    }

    /// The recomputation of the value `op` defines, if `op` is a constant or pure op.
    pub(crate) fn op<R>(op: &sim_ir::Op<R>) -> Option<Self> {
        Some(match *op {
            sim_ir::Op::Const(_, c) => Self::Const(c),
            sim_ir::Op::Bin(_, o, a, b) => Self::Bin(o, a.ty(), slot(a), slot(b)),
            sim_ir::Op::Un(d, o, a) => Self::Un(o, a.ty(), d.ty(), slot(a)),
            sim_ir::Op::Cmp(_, o, a, b) => Self::Cmp(o, a.ty(), slot(a), slot(b)),
            sim_ir::Op::Select(_, c, a, b) => Self::Select(slot(c), slot(a), slot(b)),
            _ => return None,
        })
    }

    /// The value, from the register block `regs` and the value slots of its inputs.
    fn eval(self, vals: &Values, regs: &[u8]) -> u64 {
        match self {
            Self::Reg { off, width, ty } => read_reg(regs, off, width) & ty.mask(),
            Self::Const(c) => c,
            Self::Bin(op, ty, a, b) => semantics::bin(op, ty, vals[a], vals[b]),
            Self::Un(op, from, to, a) => semantics::un(op, from, to, vals[a]),
            Self::Cmp(op, ty, a, b) => semantics::cmp(op, ty, vals[a], vals[b]),
            Self::Select(c, a, b) => {
                if vals[c] != 0 {
                    vals[a]
                } else {
                    vals[b]
                }
            }
        }
    }
}

impl Resume {
    /// The exit at op `at` of a block with `ops` that spilled `spilled` (in spill-area order) and re-reads
    /// `reread` (value, how).
    pub(crate) fn new(
        ops: &[Op],
        at: usize,
        spilled: &[Val],
        reread: impl IntoIterator<Item = (Val, Reread)>,
    ) -> Self {
        Self {
            next: resume_point(ops, at),
            spilled: spilled.iter().map(|&v| slot(v)).collect(),
            reread: reread.into_iter().map(|(v, r)| (slot(v), r)).collect(),
        }
    }
}

impl Program {
    /// Whether the block runs with `budget` left; without it [`run`] refuses it (a `Budget` exit, nothing ran).
    #[inline]
    pub(crate) const fn runs_with(&self, budget: i64) -> bool {
        budget >= self.needed
    }

    /// Precompiles `block` (well-formed, validated by its `plan`) as the block with identity `index`, with the
    /// actions `hooks` give at its sites (profiling.md "Code hooks").
    pub(crate) fn new(block: &Block, plan: &Plan, index: u32, hooks: &dyn CodeHooks) -> Self {
        scratch::with(&WORK, |work| {
            Self::compile(block, Compiler::new(block, plan, hooks, work), index)
        })
    }

    /// The program of `block` made by `c`.
    fn compile(block: &Block, mut c: Compiler<'_>, index: u32) -> Self {
        let plan = c.plan;
        for (i, op) in block.ops().iter().enumerate() {
            if let Some(inst) = c.op(i, op) {
                c.work.insts.push(inst);
            }
        }
        let work = &*c.work;
        let total: u64 = plan.costs.iter().sum();
        let last_pc = work.pcs.last().copied().unwrap_or(block.entry_pc());
        let last = plan.costs.last().copied().unwrap_or(0);
        let end = match block.exit() {
            Terminator::Jump(t) => End::Jump(t),
            Terminator::Branch {
                cond,
                taken,
                not_taken,
            } => End::Branch {
                c: slot(cond),
                taken,
                not_taken,
            },
            Terminator::Indirect(v) => End::Indirect(slot(v), last),
            Terminator::Trap(id) => End::Word(word::pack_stop(
                Reason::Trap,
                last_pc,
                u64::from(id.0),
                last,
            )),
            Terminator::Wait(k) => End::Word(word::pack(Reason::Wait, last_pc, u64::from(k.0))),
        };
        // The cost after instruction `k` is the cost from instruction `k + 1` on.
        let mut rest = Vec::with_capacity(work.rest_from.len());
        rest.extend(work.rest_from.iter().skip(1));
        rest.push(0);
        Self {
            insts: work.insts.as_slice().into(),
            mems: work.mems.as_slice().into(),
            helpers: work.helpers.as_slice().into(),
            args: work.args.as_slice().into(),
            end,
            pcs: work.pcs.as_slice().into(),
            rest: rest.into(),
            total,
            needed: (total - last + 1).cast_signed(),
            index,
            acts: work.acts.as_slice().into(),
            mem_acts: work.mem_acts.as_slice().into(),
        }
    }

    /// Host bytes the program occupies (garbage once its block is invalidated).
    pub(crate) fn size(&self) -> usize {
        size_of_val(&*self.insts)
            + size_of_val(&*self.mems)
            + size_of_val(&*self.helpers)
            + size_of_val(&*self.args)
            + size_of_val(&*self.pcs)
            + size_of_val(&*self.rest)
            + size_of_val(&*self.acts)
            + size_of_val(&*self.mem_acts)
    }

    /// The instruction of program instruction `next` (a resume point): that of the last `Start` before it.
    fn instr_before(&self, next: usize) -> usize {
        self.insts[..next.min(self.insts.len())]
            .iter()
            .rev()
            .find_map(|inst| match *inst {
                Inst::Start(k) => Some(k as usize),
                _ => None,
            })
            .unwrap_or(0)
    }

    /// Completes the slow op before program instruction `next` (a resume point) with `value`, the result its
    /// slow path replied, as [`execute`] does after a slow call of its own: a load's destination gets the value
    /// of the access size, extended; a helper's (the sink without a result) the value masked to its type; a
    /// store has none.
    fn complete(&self, next: usize, value: u64, vals: &mut Values) {
        match self.insts[next - 1] {
            Inst::Load { d, m, .. } => {
                let op = self.mems[m as usize];
                vals[d] = op.extend(sized(value, op.size));
            }
            Inst::LoadActs { d, m, .. } => {
                let op = self.mems[self.mem_acts[m as usize].op as usize];
                vals[d] = op.extend(sized(value, op.size));
            }
            Inst::Helper { d, m } | Inst::HelperActs { d, m } => {
                vals[d] = value & self.helpers[m as usize].ty.mask();
            }
            _ => {}
        }
    }

    /// Exit word `w` of an exit after instruction `k`, with the budget refund of the instructions after `k`.
    fn exit_after(&self, rt: &mut Runtime, k: usize, w: u64) -> u64 {
        rt.set_budget(rt.budget() + self.rest[k].cast_signed());
        w
    }

    /// Runs the actions `acts` (as compiled code does at the site).
    fn act(&self, acts: Acts) {
        let (first, count) = (acts.first as usize, acts.count as usize);
        for a in &self.acts[first..first + count] {
            a.run();
        }
    }

    /// The cycles instruction `k` costs.
    fn cost(&self, k: usize) -> u64 {
        let before = k.checked_sub(1).map_or(self.total, |p| self.rest[p]);
        before - self.rest[k]
    }

    /// A slow path faulted in instruction `k`.
    fn fault(&self, rt: &mut Runtime, k: usize) -> u64 {
        self.exit_after(
            rt,
            k,
            word::pack_stop(Reason::Fault, self.pcs[k], 0, self.cost(k)),
        )
    }

    /// The exit after a block's last instruction (`vals`: the values at its end).
    fn end(&self, vals: &Values) -> u64 {
        match self.end {
            End::Jump(t) => word::pack(Reason::Jump, t, 0),
            End::Branch {
                c,
                taken,
                not_taken,
            } => {
                let t = if vals[c] != 0 { taken } else { not_taken };
                word::pack(Reason::Jump, t, 0)
            }
            End::Indirect(v, cost) => word::pack_stop(Reason::Indirect, 0, 0, cost) | vals[v],
            End::Word(w) => w,
        }
    }
}

/// The state of one precompilation.
struct Compiler<'a> {
    plan: &'a Plan,
    hooks: &'a dyn CodeHooks,
    work: &'a mut Work,
}

/// What a precompilation builds, per thread (see [`sim_types::scratch`]): a [`Program`] copies it into boxes of
/// exactly the size it keeps.
#[derive(Default)]
struct Work {
    insts: Vec<Inst>,
    mems: Vec<MemOp>,
    helpers: Vec<HelperOp>,
    args: Vec<Slot>,
    pcs: Vec<u32>,
    /// The actions of the sites (code hooks).
    acts: Vec<Action>,
    mem_acts: Vec<MemActs>,
    /// The cost of the current and later instructions, per instruction.
    rest_from: Vec<u64>,
    /// Index in `insts` of each label (by label index; labels themselves are not instructions).
    labels: Vec<u32>,
}

impl Scratch for Work {
    fn recycle(&mut self) {
        scratch::recycle(&mut self.insts);
        scratch::recycle(&mut self.mems);
        scratch::recycle(&mut self.helpers);
        scratch::recycle(&mut self.args);
        scratch::recycle(&mut self.pcs);
        scratch::recycle(&mut self.acts);
        scratch::recycle(&mut self.mem_acts);
        scratch::recycle(&mut self.rest_from);
        scratch::recycle(&mut self.labels);
    }
}

thread_local! {
    static WORK: ScratchSlot<Work> = Cell::default();
}

impl Work {
    /// Label `l` is at instruction `at`.
    fn bind(&mut self, l: sim_ir::LabelId, at: u32) {
        let i = l.0 as usize;
        if self.labels.len() <= i {
            self.labels.resize(i + 1, 0);
        }
        self.labels[i] = at;
    }
}

impl<'a> Compiler<'a> {
    fn new(block: &Block, plan: &'a Plan, hooks: &'a dyn CodeHooks, work: &'a mut Work) -> Self {
        let mut n = 0u32;
        for op in block.ops() {
            match *op {
                Op::Label(l) => work.bind(l, n),
                _ => n += 1,
            }
        }
        let mut rest = plan.costs.iter().sum::<u64>();
        work.rest_from.extend(plan.costs.iter().map(|&c| {
            let now = rest;
            rest -= c;
            now
        }));
        work.insts.reserve(n as usize);
        Self { plan, hooks, work }
    }

    /// The cost of the current instruction and the ones after it.
    fn rest(&self) -> u64 {
        self.work.rest_from[self.work.pcs.len() - 1]
    }

    /// The instruction of op `i` (`None` for a label).
    fn op(&mut self, at: usize, op: &Op) -> Option<Inst> {
        Some(match *op {
            Op::InstrStart { pc, .. } => {
                #[expect(clippy::cast_possible_truncation, reason = "instructions per block")]
                let k = self.work.pcs.len() as u32;
                self.work.pcs.push(pc);
                Inst::Start(k)
            }
            Op::GetReg(d, r) => Self::get(d, r),
            Op::SetReg(r, v) => Self::set(r, v),
            Op::Const(d, c) => Inst::Const { d: slot(d), c },
            Op::Bin(d, o, a, b) => bin(o, a.ty(), slot(d), slot(a), slot(b)),
            Op::Un(d, o, a) => un(o, a.ty(), d.ty(), slot(d), slot(a)),
            Op::Cmp(d, o, a, b) => cmp(o, a.ty(), slot(d), slot(a), slot(b)),
            Op::Select(d, c, a, b) => Inst::Select {
                d: slot(d),
                c: slot(c),
                a: slot(a),
                b: slot(b),
            },
            Op::AddCarry {
                res,
                carry,
                overflow,
                a,
                b,
                carry_in,
            } => carry_op(true, res, [carry, overflow], [a, b, carry_in]),
            Op::SubBorrow {
                res,
                borrow,
                overflow,
                a,
                b,
                borrow_in,
            } => carry_op(false, res, [borrow, overflow], [a, b, borrow_in]),
            Op::Load {
                dst,
                addr,
                size,
                signed,
                kind,
                unprivileged,
            } => self.load(at, (dst, addr), (size, kind, unprivileged), signed),
            Op::Store {
                addr,
                val,
                size,
                kind,
                unprivileged,
            } => self.store(at, (addr, val), (size, kind, unprivileged)),
            Op::Helper { dst, id, ref args } => self.helper_call(id, args, dst),
            Op::Label(_) => return None,
            Op::BranchIf(c, l) => Inst::Branch {
                c: slot(c),
                to: self.work.labels[l.0 as usize],
            },
        })
    }

    /// The actions hooks give at `site`, appended to the program's.
    fn acts(&mut self, site: Site) -> Acts {
        let actions = Actions::at(self.hooks, site).into_vec();
        #[expect(clippy::cast_possible_truncation, reason = "actions per block")]
        let acts = Acts {
            first: self.work.acts.len() as u32,
            count: actions.len() as u32,
        };
        self.work.acts.extend(actions);
        acts
    }

    /// The actions of the `SlowCall` site of `kind` of the current instruction.
    fn slow_call(&mut self, kind: SlowCall) -> Acts {
        let pc = self.work.pcs.last().copied().unwrap_or(0);
        let unit = self.plan.unit;
        self.acts(Site::SlowCall { unit, pc, kind })
    }

    /// Load op `at` of `size`, `kind` and privilege into `dst` from address `addr`.
    fn load(
        &mut self,
        at: usize,
        (dst, addr): (Val, Val),
        (size, kind, unprivileged): (Size, AccessKind, bool),
        signed: bool,
    ) -> Inst {
        let info = info::access(size, kind, unprivileged, self.rest());
        match self.mem(at, size, info, Dir::Load(signed, dst.ty())) {
            Ok(m) => match self.mem_acts(m) {
                Some(m) => Inst::LoadActs {
                    d: slot(dst),
                    a: slot(addr),
                    m,
                },
                None => Inst::Load {
                    d: slot(dst),
                    a: slot(addr),
                    m,
                },
            },
            Err(f) => Inst::Fail(f),
        }
    }

    /// Store op `at` of `size`, `kind` and privilege of `val` to address `addr`.
    fn store(
        &mut self,
        at: usize,
        (addr, val): (Val, Val),
        (size, kind, unprivileged): (Size, AccessKind, bool),
    ) -> Inst {
        let info = info::access(size, kind, unprivileged, self.rest());
        match self.mem(at, size, info, Dir::Store) {
            Ok(m) => match self.mem_acts(m) {
                Some(m) => Inst::StoreActs {
                    a: slot(addr),
                    v: slot(val),
                    m,
                },
                None => Inst::Store {
                    a: slot(addr),
                    v: slot(val),
                    m,
                },
            },
            Err(f) => Inst::Fail(f),
        }
    }

    /// `d = ` the register at slot `s`.
    fn get(d: Val, s: PlannedReg) -> Inst {
        match (s.width(), d.ty()) {
            (4, Ty::I32) => Inst::Get32 {
                d: slot(d),
                off: s.offset(),
            },
            (width, ty) => Inst::Get {
                d: slot(d),
                off: s.offset(),
                width,
                ty,
            },
        }
    }

    /// The register at slot `s` ` = v`.
    fn set(s: PlannedReg, v: Val) -> Inst {
        match s.width() {
            4 => Inst::Set32 {
                v: slot(v),
                off: s.offset(),
            },
            width => Inst::Set {
                v: slot(v),
                off: s.offset(),
                width,
            },
        }
    }

    /// The memory op of op `i`, or its fault-table index if the access is at a constant unmapped address.
    /// The call of helper `id` with `args` into `dst`, with the actions of its site if it has any.
    fn helper_call(&mut self, id: HelperId, args: &[Val], dst: Option<Val>) -> Inst {
        let m = self.helper(info::helper(id, self.rest()), args, dst.map(Val::ty));
        if self.work.helpers[m as usize].acts.is_empty() {
            Inst::Helper { d: opt(dst), m }
        } else {
            Inst::HelperActs { d: opt(dst), m }
        }
    }

    /// The index of the actions of memory op `m` in `mem_acts`, if it has any (they are pushed with the op).
    fn mem_acts(&self, m: u32) -> Option<u32> {
        let k = self.work.mem_acts.len().checked_sub(1)?;
        #[expect(clippy::cast_possible_truncation, reason = "memory ops per block")]
        (self.work.mem_acts[k].op == m).then_some(k as u32)
    }

    fn mem(&mut self, i: usize, size: Size, info: u64, dir: Dir) -> Result<u32, u32> {
        let fast = match (self.plan.path(i), dir) {
            (Path::Generic, _) => Fast::Generic,
            // A baked load reads without a check: its pages keep host memory for the runtime's lifetime, and
            // a page that gets `SLOW_ACCESS` invalidates the block.
            (Path::Direct { .. }, Dir::Load(..)) => Fast::Masked(0),
            (Path::Direct { mask, .. } | Path::Paged { mask, .. }, _) => Fast::Masked(mask),
            // The slow path serves an image word itself, from the kind byte (its `info` leaves the image to it).
            (Path::Slow | Path::Image { .. }, _) => Fast::Never,
            #[expect(clippy::cast_possible_truncation, reason = "faults per block")]
            (Path::Fault(f), _) => return Err(f as u32),
        };
        let (signed, ty, store) = match dir {
            Dir::Load(signed, ty) => (signed, ty, false),
            Dir::Store => (false, Ty::I32, true),
        };
        let unit = self.plan.unit;
        let fast_acts = if matches!(fast, Fast::Never) {
            Acts::default()
        } else {
            self.acts(Site::FastAccess { unit, store })
        };
        let kind = if store {
            SlowCall::Store
        } else {
            SlowCall::Load
        };
        let slow_acts = self.slow_call(kind);
        self.work.mems.push(MemOp {
            size,
            fast,
            info,
            signed,
            ty,
        });
        #[expect(clippy::cast_possible_truncation, reason = "memory ops per block")]
        let op = self.work.mems.len() as u32 - 1;
        if !(fast_acts.is_empty() && slow_acts.is_empty()) {
            self.work.mem_acts.push(MemActs {
                op,
                fast: fast_acts,
                slow: slow_acts,
            });
        }
        Ok(op)
    }

    fn helper(&mut self, info: u64, args: &[Val], ty: Option<Ty>) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "helper arguments per block"
        )]
        let first = self.work.args.len() as u32;
        self.work.args.extend(args.iter().map(|&v| slot(v)));
        #[expect(
            clippy::cast_possible_truncation,
            reason = "at most 255 (validated by the plan)"
        )]
        let count = args.len() as u8;
        let acts = self.slow_call(SlowCall::Helper);
        self.work.helpers.push(HelperOp {
            first,
            count,
            acts,
            info,
            ty: ty.unwrap_or(Ty::I64),
        });
        #[expect(clippy::cast_possible_truncation, reason = "helper calls per block")]
        let m = self.work.helpers.len() as u32 - 1;
        m
    }
}

fn bin(op: BinOp, ty: Ty, d: Slot, a: Slot, b: Slot) -> Inst {
    match (op, ty) {
        (BinOp::Add, Ty::I32) => Inst::Add32 { d, a, b },
        (BinOp::Sub, Ty::I32) => Inst::Sub32 { d, a, b },
        (BinOp::Mul, Ty::I32) => Inst::Mul32 { d, a, b },
        (BinOp::Shl, Ty::I32) => Inst::Shl32 { d, a, b },
        (BinOp::LShr, Ty::I32) => Inst::LShr32 { d, a, b },
        (BinOp::AShr, Ty::I32) => Inst::AShr32 { d, a, b },
        (BinOp::RotR, Ty::I32) => Inst::RotR32 { d, a, b },
        (BinOp::And, _) => Inst::And { d, a, b },
        (BinOp::Or, _) => Inst::Or { d, a, b },
        (BinOp::Xor, _) => Inst::Xor { d, a, b },
        (op, ty) => Inst::Bin { op, ty, d, a, b },
    }
}

fn un(op: UnOp, from: Ty, to: Ty, d: Slot, a: Slot) -> Inst {
    match op {
        UnOp::Not => Inst::Not { d, a, ty: from },
        UnOp::ZeroExtend => Inst::Zext { d, a },
        UnOp::Truncate => Inst::Trunc { d, a, ty: to },
        UnOp::SignExtend => Inst::Sext { d, a, from, to },
        op => Inst::Un { op, from, to, d, a },
    }
}

fn cmp(op: CmpOp, ty: Ty, d: Slot, a: Slot, b: Slot) -> Inst {
    // Values are zero-extended, so unsigned comparisons and equality do not depend on the type.
    match (op, ty) {
        (CmpOp::Eq, _) => Inst::Eq { d, a, b },
        (CmpOp::Ne, _) => Inst::Ne { d, a, b },
        (CmpOp::LtUnsigned, _) => Inst::LtU { d, a, b },
        (CmpOp::LeUnsigned, _) => Inst::LeU { d, a, b },
        (CmpOp::GtUnsigned, _) => Inst::GtU { d, a, b },
        (CmpOp::GeUnsigned, _) => Inst::GeU { d, a, b },
        (CmpOp::LtSigned, Ty::I32) => Inst::Lt32 { d, a, b },
        (CmpOp::LeSigned, Ty::I32) => Inst::Le32 { d, a, b },
        (CmpOp::GtSigned, Ty::I32) => Inst::Gt32 { d, a, b },
        (CmpOp::GeSigned, Ty::I32) => Inst::Ge32 { d, a, b },
        (op, ty) => Inst::Cmp { op, ty, d, a, b },
    }
}

/// Whether a memory op loads (sign- or zero-extending into its destination type) or stores.
#[derive(Clone, Copy)]
enum Dir {
    Load(bool, Ty),
    Store,
}

/// `AddCarry` (`add`) or `SubBorrow` with result `res`, the flags `[carry or borrow, overflow]` and the
/// operands `[a, b, carry or borrow in]`.
fn carry_op(add: bool, res: Val, [c, o]: [Option<Val>; 2], [a, b, cin]: [Val; 3]) -> Inst {
    let ty = res.ty();
    let (res, carry, ovf, a, b, cin) = (slot(res), opt(c), opt(o), slot(a), slot(b), slot(cin));
    match (add, ty) {
        (true, Ty::I32) => Inst::AddC32 {
            res,
            carry,
            ovf,
            a,
            b,
            cin,
        },
        (false, Ty::I32) => Inst::SubB32 {
            res,
            borrow: carry,
            ovf,
            a,
            b,
            bin: cin,
        },
        (add, ty) => Inst::Carry {
            add,
            ty,
            res,
            carry,
            ovf,
            a,
            b,
            cin,
        },
    }
}

/// The value slots of a run ([`SLOTS`] of them).
pub(crate) struct Values(ZeroedSlice<u64>);

impl Values {
    pub(crate) fn new() -> Self {
        Self(ZeroedSlice::zeroed(SLOTS))
    }
}

impl std::ops::Index<Slot> for Values {
    type Output = u64;

    fn index(&self, s: Slot) -> &u64 {
        &self.0[usize::from(s)]
    }
}

impl std::ops::IndexMut<Slot> for Values {
    fn index_mut(&mut self, s: Slot) -> &mut u64 {
        &mut self.0[usize::from(s)]
    }
}

/// What the execution of a block needs besides its program: the runtime (budget, guest memory), the slow
/// paths, the value slots and a buffer for helper arguments.
pub(crate) struct Exec<'r, 'h, E: Env> {
    pub(crate) rt: &'r mut Runtime,
    pub(crate) h: &'r mut Handler<'h, E>,
    pub(crate) vals: &'r mut Values,
    /// Helper arguments (capacity for 255, so filling it never allocates).
    pub(crate) args: &'r mut Vec<u64>,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "keeps the low 32 bits by design"
)]
const fn low32(x: u64) -> u32 {
    x as u32
}

/// `n` bytes of the register block at `off`.
fn reg_bytes<const N: usize>(regs: &[u8], off: u32) -> [u8; N] {
    let o = off as usize;
    let mut b = [0; N];
    b.copy_from_slice(&regs[o..o + N]);
    b
}

/// The register of `width` bytes at `off`.
fn read_reg(regs: &[u8], off: u32, width: u8) -> u64 {
    let (o, w) = (off as usize, usize::from(width));
    let mut b = [0; 8];
    b[..w].copy_from_slice(&regs[o..o + w]);
    u64::from_le_bytes(b)
}

/// Writes the low `width` bytes of `x` to the register at `off`.
fn write_reg(regs: &mut [u8], off: u32, width: u8, x: u64) {
    let (o, w) = (off as usize, usize::from(width));
    regs[o..o + w].copy_from_slice(&x.to_le_bytes()[..w]);
}

/// The low `size` bits of a slow-path load's value.
fn sized(value: u64, size: Size) -> u32 {
    low32(value & (u64::MAX >> (64 - size.bits())))
}

impl MemOp {
    /// The fast path's mask for an access at `addr`, or `None` if the access takes the slow path anyway (in the
    /// rest of an instruction after a stop request, every access does).
    fn mask(self, addr: u32, store: bool, stop: bool) -> Option<usize> {
        match self.fast {
            _ if stop => None,
            Fast::Generic => Some(slow_mask(addr, self.size, store)),
            Fast::Masked(m) => Some(m),
            Fast::Never => None,
        }
    }

    /// A loaded `raw` value (of the access size) extended to the destination.
    fn extend(self, raw: u32) -> u64 {
        if self.signed {
            semantics::sign_extend(u64::from(raw), self.size.bits()).cast_unsigned()
                & self.ty.mask()
        } else {
            u64::from(raw)
        }
    }
}

/// Records a slow path's status: whether it faulted; a stop request is remembered in `stop`.
const fn faulted(status: Status, stop: &mut bool) -> bool {
    match status {
        Status::Continue => false,
        Status::Stop => {
            *stop = true;
            false
        }
        Status::Fault => true,
    }
}

#[inline(never)]
fn slow_load<E: Env>(
    rt: &mut Runtime,
    h: &mut Handler<'_, E>,
    current: u32,
    addr: u32,
    info: u64,
) -> Reply {
    h.load(rt.slow(current), addr, info)
}

#[inline(never)]
fn slow_store<E: Env>(
    rt: &mut Runtime,
    h: &mut Handler<'_, E>,
    current: u32,
    (addr, value): (u32, u32),
    info: u64,
) -> Status {
    h.store(rt.slow(current), addr, value, info)
}

#[inline(never)]
fn slow_helper<E: Env>(
    rt: &mut Runtime,
    h: &mut Handler<'_, E>,
    current: u32,
    args: &[u64],
    info: u64,
) -> Reply {
    h.helper(rt.slow(current), args, info)
}

/// Runs `prog` on the register block of the slow paths' environment; returns the exit word (as generated code
/// does).
#[inline(never)]
pub(crate) fn run<E: Env>(prog: &Program, exec: Exec<'_, '_, E>) -> u64 {
    let budget = exec.rt.budget();
    if !prog.runs_with(budget) {
        return word::pack(Reason::Budget, prog.index, 0);
    }
    exec.rt.set_budget(budget - prog.total.cast_signed());
    execute(prog, exec, (0, 0, false))
}

/// Runs the rest of the block of `prog` after a slow op whose slow path in generated code asked to stop (its
/// `Resume` exit `exit`): copies the values the code spilled from the runtime's spill area into their slots,
/// completes the op with the result its slow path left in the frame and re-reads the others, then runs from the program instruction after the op with every later access on the slow
/// path; the block's cost is charged already. Returns the exit word: `Stop` at the next instruction boundary, a
/// fault, or after the block's last instruction its end.
#[cold]
#[inline(never)]
pub(crate) fn resume<E: Env>(prog: &Program, exit: &Resume, exec: Exec<'_, '_, E>) -> u64 {
    for (k, &d) in exit.spilled.iter().enumerate() {
        exec.vals[d] = exec.rt.spilled(k);
    }
    prog.complete(exit.next, exec.rt.slow_value(), exec.vals);
    let regs = exec.h.registers();
    for &(d, r) in &exit.reread {
        exec.vals[d] = r.eval(exec.vals, regs);
    }
    let next = exit.next;
    execute(prog, exec, (next, prog.instr_before(next), true))
}

/// The interpreter's loop: runs `prog` from program instruction `next` (in the instruction with index `instr`,
/// `stop` whether a stop was requested in it; [`run`]: the start, after the budget check and charge; [`resume`]:
/// after the stop) and returns the exit word. Inlined into each entry with its constant start, so that a run
/// from the start pays nothing for resuming (callgrind, `interpreted/direct_flash`: +6 Ir per block with a
/// run-time choice) and [`run`] keeps its two arguments (+2 Ir per block in `hybrid::interpret` for the start
/// passed as a third).
#[expect(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    reason = "the interpreter's dispatch loop: one match arm per instruction kind (table-shaped), in one \
              function so that the loop state stays in registers (measured, execution.md M2)"
)]
#[expect(
    clippy::inline_always,
    reason = "callgrind `interpreted/direct_flash`: +2 Ir per block out of line (see above)"
)]
#[inline(always)]
fn execute<E: Env>(
    prog: &Program,
    exec: Exec<'_, '_, E>,
    (mut next, mut instr, mut stop): (usize, usize, bool),
) -> u64 {
    let Exec {
        rt,
        h: cb,
        vals,
        args,
    } = exec;
    let mut regs = cb.registers();
    // The memory and helper instructions, with the actions of their sites or without (a literal `acts`: an
    // instruction without actions has no branch for them).
    // The memory op of instruction operand `m`: itself, or with actions the op its `mem_acts` entry names.
    macro_rules! mem {
        ($m:expr, true) => {
            prog.mem_acts[$m as usize].op as usize
        };
        ($m:expr, false) => {
            $m as usize
        };
    }
    // The action of the site of instruction operand `m` on its `fast` or `slow` path with actions; without, no code (an
    // instruction without actions has no branch for them).
    macro_rules! act {
        (true, $m:expr, $path:ident) => {
            prog.act(prog.mem_acts[$m as usize].$path)
        };
        (false, $m:expr, $path:ident) => {};
    }
    macro_rules! load {
        ($d:expr, $a:expr, $m:expr, $acts:tt) => {{
            let op = prog.mems[mem!($m, $acts)];
            let addr = low32(vals[$a]);
            let fast = op
                .mask(addr, false, stop)
                .and_then(|mask| rt.memory().load(addr, op.size, mask));
            let (raw, status) = if let Some(raw) = fast {
                act!($acts, $m, fast);
                (raw, Status::Continue)
            } else {
                act!($acts, $m, slow);
                let reply = slow_load(rt, cb, prog.index, addr, op.info);
                regs = cb.registers();
                (sized(reply.value, op.size), reply.status)
            };
            if faulted(status, &mut stop) {
                return prog.fault(rt, instr);
            }
            vals[$d] = op.extend(raw);
        }};
    }
    macro_rules! store {
        ($a:expr, $v:expr, $m:expr, $acts:tt) => {{
            let op = prog.mems[mem!($m, $acts)];
            let (addr, value) = (low32(vals[$a]), low32(vals[$v]));
            let fast = op
                .mask(addr, true, stop)
                .is_some_and(|mask| rt.store(addr, op.size, mask, value));
            let status = if fast {
                act!($acts, $m, fast);
                Status::Continue
            } else {
                act!($acts, $m, slow);
                let status = slow_store(rt, cb, prog.index, (addr, value), op.info);
                regs = cb.registers();
                status
            };
            if faulted(status, &mut stop) {
                return prog.fault(rt, instr);
            }
        }};
    }
    macro_rules! helper {
        ($d:expr, $m:expr, $acts:literal) => {{
            let op = prog.helpers[$m as usize];
            let (first, count) = (op.first as usize, usize::from(op.count));
            args.clear();
            args.extend(prog.args[first..first + count].iter().map(|&s| vals[s]));
            if $acts {
                prog.act(op.acts);
            }
            let reply = slow_helper(rt, cb, prog.index, args, op.info);
            regs = cb.registers();
            if faulted(reply.status, &mut stop) {
                return prog.fault(rt, instr);
            }
            vals[$d] = reply.value & op.ty.mask();
        }};
    }
    while let Some(&inst) = prog.insts.get(next) {
        next += 1;
        match inst {
            Inst::Start(k) => {
                if stop {
                    let w = word::pack(Reason::Stop, prog.pcs[k as usize], 0);
                    return prog.exit_after(rt, instr, w);
                }
                instr = k as usize;
            }
            Inst::Get32 { d, off } => vals[d] = u64::from(u32::from_le_bytes(reg_bytes(regs, off))),
            Inst::Get { d, off, width, ty } => vals[d] = read_reg(regs, off, width) & ty.mask(),
            Inst::Set32 { v, off } => {
                let o = off as usize;
                regs[o..o + 4].copy_from_slice(&low32(vals[v]).to_le_bytes());
            }
            Inst::Set { v, off, width } => write_reg(regs, off, width, vals[v]),
            Inst::Const { d, c } => vals[d] = c,
            Inst::Add32 { d, a, b } => {
                vals[d] = u64::from(low32(vals[a]).wrapping_add(low32(vals[b])));
            }
            Inst::Sub32 { d, a, b } => {
                vals[d] = u64::from(low32(vals[a]).wrapping_sub(low32(vals[b])));
            }
            Inst::Mul32 { d, a, b } => {
                vals[d] = u64::from(low32(vals[a]).wrapping_mul(low32(vals[b])));
            }
            Inst::Shl32 { d, a, b } => {
                let amount = vals[b];
                vals[d] = if amount >= 32 {
                    0
                } else {
                    u64::from(low32(vals[a]) << amount)
                };
            }
            Inst::LShr32 { d, a, b } => {
                let amount = vals[b];
                vals[d] = if amount >= 32 { 0 } else { vals[a] >> amount };
            }
            Inst::AShr32 { d, a, b } => {
                let shifted = low32(vals[a]).cast_signed() >> vals[b].min(31);
                vals[d] = u64::from(shifted.cast_unsigned());
            }
            Inst::RotR32 { d, a, b } => {
                vals[d] = u64::from(low32(vals[a]).rotate_right(low32(vals[b] % 32)));
            }
            Inst::And { d, a, b } => vals[d] = vals[a] & vals[b],
            Inst::Or { d, a, b } => vals[d] = vals[a] | vals[b],
            Inst::Xor { d, a, b } => vals[d] = vals[a] ^ vals[b],
            Inst::Bin { op, ty, d, a, b } => vals[d] = semantics::bin(op, ty, vals[a], vals[b]),
            Inst::Not { d, a, ty } => vals[d] = !vals[a] & ty.mask(),
            Inst::Zext { d, a } => vals[d] = vals[a],
            Inst::Trunc { d, a, ty } => vals[d] = vals[a] & ty.mask(),
            Inst::Sext { d, a, from, to } => {
                vals[d] = semantics::sign_extend(vals[a], from.bits()).cast_unsigned() & to.mask();
            }
            Inst::Un { op, from, to, d, a } => vals[d] = semantics::un(op, from, to, vals[a]),
            Inst::Eq { d, a, b } => vals[d] = u64::from(vals[a] == vals[b]),
            Inst::Ne { d, a, b } => vals[d] = u64::from(vals[a] != vals[b]),
            Inst::LtU { d, a, b } => vals[d] = u64::from(vals[a] < vals[b]),
            Inst::LeU { d, a, b } => vals[d] = u64::from(vals[a] <= vals[b]),
            Inst::GtU { d, a, b } => vals[d] = u64::from(vals[a] > vals[b]),
            Inst::GeU { d, a, b } => vals[d] = u64::from(vals[a] >= vals[b]),
            Inst::Lt32 { d, a, b } => vals[d] = u64::from(signed32(vals[a]) < signed32(vals[b])),
            Inst::Le32 { d, a, b } => vals[d] = u64::from(signed32(vals[a]) <= signed32(vals[b])),
            Inst::Gt32 { d, a, b } => vals[d] = u64::from(signed32(vals[a]) > signed32(vals[b])),
            Inst::Ge32 { d, a, b } => vals[d] = u64::from(signed32(vals[a]) >= signed32(vals[b])),
            Inst::Cmp { op, ty, d, a, b } => vals[d] = semantics::cmp(op, ty, vals[a], vals[b]),
            Inst::Select { d, c, a, b } => vals[d] = if vals[c] != 0 { vals[a] } else { vals[b] },
            Inst::AddC32 {
                res,
                carry,
                ovf,
                a,
                b,
                cin,
            } => {
                let (lhs, rhs) = (low32(vals[a]), low32(vals[b]));
                let wide = u64::from(lhs) + u64::from(rhs) + vals[cin];
                let sum = low32(wide);
                vals[res] = u64::from(sum);
                vals[carry] = wide >> 32;
                vals[ovf] = u64::from(((lhs ^ sum) & (rhs ^ sum)) >> 31);
            }
            Inst::SubB32 {
                res,
                borrow,
                ovf,
                a,
                b,
                bin,
            } => {
                let (lhs, rhs) = (low32(vals[a]), low32(vals[b]));
                let subtrahend = u64::from(rhs) + vals[bin];
                let diff = low32(u64::from(lhs).wrapping_sub(subtrahend));
                vals[res] = u64::from(diff);
                vals[borrow] = u64::from(u64::from(lhs) < subtrahend);
                vals[ovf] = u64::from(((lhs ^ rhs) & (lhs ^ diff)) >> 31);
            }
            Inst::Carry {
                add,
                ty,
                res,
                carry,
                ovf,
                a,
                b,
                cin,
            } => {
                let flags = if add {
                    semantics::add_carry(ty, vals[a], vals[b], vals[cin])
                } else {
                    semantics::sub_borrow(ty, vals[a], vals[b], vals[cin])
                };
                (vals[res], vals[carry], vals[ovf]) = (flags.res, flags.carry, flags.overflow);
            }
            Inst::Load { d, a, m } => load!(d, a, m, false),
            Inst::LoadActs { d, a, m } => load!(d, a, m, true),
            Inst::Store { a, v, m } => store!(a, v, m, false),
            Inst::StoreActs { a, v, m } => store!(a, v, m, true),
            Inst::Fail(f) => {
                let w = word::pack_stop(
                    Reason::ConstFault,
                    prog.index,
                    u64::from(f),
                    prog.cost(instr),
                );
                return prog.exit_after(rt, instr, w);
            }
            Inst::Helper { d, m } => helper!(d, m, false),
            Inst::HelperActs { d, m } => helper!(d, m, true),
            Inst::Branch { c, to } => {
                if vals[c] != 0 {
                    next = to as usize;
                }
            }
        }
    }
    prog.end(vals)
}

/// The low 32 bits of `x` as a signed number.
const fn signed32(x: u64) -> i32 {
    low32(x).cast_signed()
}
