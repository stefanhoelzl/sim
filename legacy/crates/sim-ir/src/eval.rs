//! Test-only reference evaluator (cargo feature `eval`; never an engine, crates/sim-ir/README.md "Decisions").
//!
//! Executes a [`Block`] against an abstract [`EvalState`]. The semantics here are the reference
//! the JIT lowering is tested against:
//! - Values are bit patterns zero-extended in a `u64`; pure ops follow [`crate::semantics`].
//! - `InstrStart` calls [`EvalState::instr_start`] and sets the PC reported with a fault.
//! - `GetReg`/`SetReg` read/write the state; a read value is masked to its type.
//! - `Load`: [`EvalState::load`] of `size`, masked to `size`, then zero- or sign-extended to the result type.
//! - `Store`: [`EvalState::store`] of the low `size` bits.
//! - `Helper`: [`EvalState::helper`] with the argument values; the result is masked to the result type.
//! - `BranchIf`: if the condition is 1, ops up to the target `Label` are skipped.
//! - A fault from the state stops the block immediately: earlier effects stay, later ops do not run.

use sim_types::{AccessKind, Addr, Size};

use crate::RegId;
use crate::op::{Block, Op, Terminator};
use crate::semantics::{self, WithFlags, sign_extend};
use crate::types::{HelperId, LabelId, TrapId, Val, WaitKind};

/// The guest state an evaluated block reads and writes.
pub trait EvalState {
    /// A synchronous fault (bus fault, helper-raised exception, ...).
    type Fault;

    /// Called at every `InstrStart`.
    fn instr_start(&mut self, _pc: u32, _cycles: u16) {}
    /// Current register value (only the bits of the register's type are used).
    fn reg(&mut self, reg: RegId) -> u64;
    /// Writes a register (the value is zero-extended from the register's type).
    fn set_reg(&mut self, reg: RegId, value: u64);
    /// Memory read of `size` bytes; `kind` is the access kind and the unprivileged flag as [`Op::Load`]
    /// carries them.
    ///
    /// # Errors
    /// The fault that stops the block.
    fn load(
        &mut self,
        addr: Addr,
        size: Size,
        kind: (AccessKind, bool),
    ) -> Result<u32, Self::Fault>;
    /// Memory write of the low `size` bytes of `value`; `kind` as for [`EvalState::load`].
    ///
    /// # Errors
    /// The fault that stops the block.
    fn store(
        &mut self,
        addr: Addr,
        size: Size,
        value: u32,
        kind: (AccessKind, bool),
    ) -> Result<(), Self::Fault>;
    /// Calls a helper; the return value is ignored when the op has no result.
    ///
    /// # Errors
    /// The fault that stops the block.
    fn helper(&mut self, id: HelperId, args: &[u64]) -> Result<u64, Self::Fault>;
}

/// How an evaluated block ended normally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    /// Continue at this guest address (`Jump`, or the chosen side of `Branch`).
    Jump(u32),
    /// Continue at this computed address (`Indirect`).
    Indirect(u32),
    /// `Trap` terminator.
    Trap(TrapId),
    /// `Wait` terminator.
    Wait(WaitKind),
}

/// A fault that stopped the block in the instruction at `pc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abort<F> {
    /// PC of the last `InstrStart` before the fault.
    pub pc: u32,
    /// The state's fault.
    pub fault: F,
}

#[derive(Default)]
struct Values(Vec<u64>);

impl Values {
    fn get(&self, v: Val) -> u64 {
        self.0.get(v.slot()).copied().unwrap_or(0)
    }

    fn set(&mut self, v: Val, x: u64) {
        if self.0.len() <= v.slot() {
            self.0.resize(v.slot() + 1, 0);
        }
        self.0[v.slot()] = x & v.ty().mask();
    }

    /// Sets the result of a flag-producing op and the flags it was asked for.
    fn set_with_flags(
        &mut self,
        res: Val,
        carry: Option<Val>,
        overflow: Option<Val>,
        r: WithFlags,
    ) {
        self.set(res, r.res);
        if let Some(c) = carry {
            self.set(c, r.carry);
        }
        if let Some(o) = overflow {
            self.set(o, r.overflow);
        }
    }
}

fn addr(vals: &Values, v: Val) -> Addr {
    Addr::new(low32(vals.get(v)))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "keeps the low 32 bits by design"
)]
const fn low32(x: u64) -> u32 {
    x as u32
}

/// The low `size` bits of a loaded word.
fn sized(raw: u32, size: Size) -> u64 {
    u64::from(raw) & (u64::MAX >> (64 - size.bits()))
}

/// `AddCarry` / `SubBorrow`: the wrapped result and the flags the op asks for.
fn with_flags(op: &Op, vals: &mut Values) {
    if let Op::AddCarry {
        res,
        carry,
        overflow,
        a,
        b,
        carry_in,
    } = *op
    {
        let r = semantics::add_carry(a.ty(), vals.get(a), vals.get(b), vals.get(carry_in));
        vals.set_with_flags(res, carry, overflow, r);
    }
    if let Op::SubBorrow {
        res,
        borrow,
        overflow,
        a,
        b,
        borrow_in,
    } = *op
    {
        let r = semantics::sub_borrow(a.ty(), vals.get(a), vals.get(b), vals.get(borrow_in));
        vals.set_with_flags(res, borrow, overflow, r);
    }
}

/// The low `size` bits of a loaded word, zero- or sign-extended.
fn extend(raw: u32, size: Size, signed: bool) -> u64 {
    let value = sized(raw, size);
    if signed {
        sign_extend(value, size.bits()).cast_unsigned()
    } else {
        value
    }
}

/// Runs `block` against `state`.
///
/// # Errors
/// The first fault raised by the state, with the PC of the faulting instruction.
///
/// ```
/// use sim_ir::{eval::*, *};
/// # #[derive(Default)] struct S { regs: [u64; 2] }
/// # impl EvalState for S {
/// #     type Fault = ();
/// #     fn reg(&mut self, r: RegId) -> u64 { self.regs[r.0 as usize] }
/// #     fn set_reg(&mut self, r: RegId, v: u64) { self.regs[r.0 as usize] = v }
/// #     fn load(&mut self, _: sim_types::Addr, _: Size, _: (AccessKind, bool)) -> Result<u32, ()> { Err(()) }
/// #     fn store(&mut self, _: sim_types::Addr, _: Size, _: u32, _: (AccessKind, bool)) -> Result<(), ()> { Err(()) }
/// #     fn helper(&mut self, _: HelperId, _: &[u64]) -> Result<u64, ()> { Err(()) }
/// # }
/// let mut b = Builder::new(0);
/// b.instr(0, 1);
/// let x = b.get_reg(Ty::I32, RegId(0));
/// let y = b.un(UnOp::ByteSwap, x);
/// b.set_reg(RegId(1), y);
/// let block = b.finish(Terminator::Indirect(y)).unwrap();
/// let mut s = S { regs: [0x1122_3344, 0] };
/// assert_eq!(eval(&block, &mut s), Ok(Exit::Indirect(0x4433_2211)));
/// assert_eq!(s.regs[1], 0x4433_2211);
/// ```
pub fn eval<S: EvalState>(block: &Block, state: &mut S) -> Result<Exit, Abort<S::Fault>> {
    let mut vals = Values::default();
    let mut pc = block.entry_pc;
    let mut skip_to: Option<LabelId> = None;
    for op in &block.ops {
        if let Some(target) = skip_to {
            if *op == Op::Label(target) {
                skip_to = None;
            }
            continue;
        }
        if let Op::InstrStart { pc: p, .. } = op {
            pc = *p;
        }
        skip_to = step(op, &mut vals, state).map_err(|fault| Abort { pc, fault })?;
    }
    Ok(match block.exit {
        Terminator::Jump(t) => Exit::Jump(t),
        Terminator::Branch {
            cond,
            taken,
            not_taken,
        } => Exit::Jump(if vals.get(cond) == 1 {
            taken
        } else {
            not_taken
        }),
        Terminator::Indirect(v) => Exit::Indirect(low32(vals.get(v))),
        Terminator::Trap(t) => Exit::Trap(t),
        Terminator::Wait(w) => Exit::Wait(w),
    })
}

/// Executes one op; returns the label to skip to, if a branch is taken.
fn step<S: EvalState>(
    op: &Op,
    vals: &mut Values,
    state: &mut S,
) -> Result<Option<LabelId>, S::Fault> {
    match op {
        Op::InstrStart { pc, cycles } => state.instr_start(*pc, *cycles),
        Op::GetReg(d, r) => vals.set(*d, state.reg(*r)),
        Op::SetReg(r, v) => state.set_reg(*r, vals.get(*v)),
        Op::Const(d, c) => vals.set(*d, *c),
        Op::Bin(d, o, a, b) => vals.set(*d, semantics::bin(*o, a.ty(), vals.get(*a), vals.get(*b))),
        Op::Un(d, o, a) => vals.set(*d, semantics::un(*o, a.ty(), d.ty(), vals.get(*a))),
        Op::Cmp(d, o, a, b) => vals.set(*d, semantics::cmp(*o, a.ty(), vals.get(*a), vals.get(*b))),
        Op::Select(d, c, a, b) => vals.set(*d, vals.get(if vals.get(*c) == 1 { *a } else { *b })),
        Op::AddCarry { .. } | Op::SubBorrow { .. } => with_flags(op, vals),
        Op::Load {
            dst,
            addr: a,
            size,
            signed,
            kind,
            unprivileged,
        } => vals.set(
            *dst,
            extend(
                state.load(addr(vals, *a), *size, (*kind, *unprivileged))?,
                *size,
                *signed,
            ),
        ),
        Op::Store {
            addr: a,
            val,
            size,
            kind,
            unprivileged,
        } => state.store(
            addr(vals, *a),
            *size,
            low32(vals.get(*val)),
            (*kind, *unprivileged),
        )?,
        Op::Helper { dst, id, args } => {
            let args: Vec<u64> = args.iter().map(|a| vals.get(*a)).collect();
            let r = state.helper(*id, &args)?;
            if let Some(d) = dst {
                vals.set(*d, r);
            }
        }
        Op::Label(_) => {}
        Op::BranchIf(c, l) => return Ok((vals.get(*c) == 1).then_some(*l)),
    }
    Ok(None)
}
