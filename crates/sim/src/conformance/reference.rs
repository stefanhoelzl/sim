//! The reference: one instruction at a time, straight from the IR's definitions, with no cache.

use crate::exec::{Core, Executor, Isa, RunEnd};
use crate::ir::{BinOp, Extend, Op, Target, Unit};
use crate::memory::{Fault, Width};
use crate::time::CycleCount;

/// The reference executor: one instruction at a time, from the IR's definitions.
///
/// Before each instruction it checks the budget and translates the unit at the pc under the key of the current
/// state, then runs the unit's first instruction alone; the next instruction is the one at the next pc.
///
/// An executor runs a unit's later instructions under the key the unit was translated with; the reference
/// re-translates each one under the key of the state it starts in. The two agree under the contract of
/// [`Isa::translate`]: an instruction that changes the key leaves its unit, and an instruction decodes the same in
/// every unit. The test ISA keeps the contract: it ends a unit after an instruction that sets the mode.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reference;

impl<I: Isa> Executor<I> for Reference {
    fn run(&mut self, core: &mut Core<I>) -> RunEnd {
        loop {
            if !core.budget.has_time() {
                return RunEnd::BudgetSpent;
            }
            let pc = core.state.pc();
            let unit = match core
                .isa
                .translate(&core.address_space, I::translation_key(&core.state))
            {
                Ok(unit) => unit,
                Err(fault) => return RunEnd::Fault { pc, fault },
            };
            match step(&unit, core) {
                Ok(Exit::Continue) => {}
                Ok(Exit::Sync) => return RunEnd::Sync,
                Err(fault) => return RunEnd::Fault { pc, fault },
            }
        }
    }
}

enum Exit {
    Continue,
    Sync,
}

/// Where an instruction's ops lead.
enum Transfer {
    To(Target),
    Out(u32),
    Sync(u32),
}

/// Runs the first instruction of `unit`, then charges its cost and writes the next pc.
fn step<I: Isa>(unit: &Unit<I::Slot>, core: &mut Core<I>) -> Result<Exit, Fault> {
    let instruction = &unit.instructions()[0];
    let mut temps = vec![0; instruction.temps()];
    let mut charged = CycleCount::ZERO;
    let mut transfer = Transfer::To(Target::Next);
    for op in instruction.ops() {
        if let Some(t) = execute(op, &mut temps, &mut charged, core)? {
            transfer = t;
            break;
        }
    }
    core.budget
        .charge(CycleCount::from(instruction.cost()) + charged);
    let (next, exit) = match transfer {
        Transfer::To(Target::Next) => (instruction.next_pc(), Exit::Continue),
        Transfer::To(Target::Instruction(index)) => {
            (unit.instructions()[index].addr(), Exit::Continue)
        }
        Transfer::Out(pc) => (pc, Exit::Continue),
        Transfer::Sync(pc) => (pc, Exit::Sync),
    };
    core.state.set_pc(next);
    Ok(exit)
}

/// Runs one op; a transfer it takes ends the instruction.
fn execute<I: Isa>(
    op: &Op<I::Slot>,
    t: &mut [u32],
    charged: &mut CycleCount,
    core: &mut Core<I>,
) -> Result<Option<Transfer>, Fault> {
    match *op {
        Op::Const { dst, value } => t[dst.index()] = value,
        Op::Get { dst, slot } => t[dst.index()] = core.state[slot],
        Op::Set { slot, src } => core.state[slot] = t[src.index()],
        Op::Binary { op, dst, a, b } => t[dst.index()] = binary(op, t[a.index()], t[b.index()]),
        Op::Select { dst, cond, a, b } => {
            t[dst.index()] = if t[cond.index()] == 0 {
                t[b.index()]
            } else {
                t[a.index()]
            }
        }
        Op::Load {
            dst,
            addr,
            width,
            extend,
            align,
        } => {
            t[dst.index()] = extended(
                core.address_space.read(t[addr.index()], width, align)?,
                width,
                extend,
            );
        }
        Op::Store {
            addr,
            value,
            width,
            align,
        } => {
            core.address_space
                .write(t[addr.index()], width, t[value.index()], align)?;
        }
        Op::Charge { amount } => {
            *charged = *charged + CycleCount::new(u64::from(t[amount.index()]));
        }
        Op::Branch { cond, target } => {
            return Ok((t[cond.index()] != 0).then_some(Transfer::To(target)));
        }
        Op::Goto { pc } => return Ok(Some(Transfer::Out(t[pc.index()]))),
        Op::Sync { pc } => return Ok(Some(Transfer::Sync(t[pc.index()]))),
    }
    Ok(None)
}

/// `value` of `width` with the upper bits set as `extend` says: all ones if signed and the top bit is set.
fn extended(value: u32, width: Width, extend: Extend) -> u32 {
    let bits = width.bytes() * 8;
    let negative = extend == Extend::Sign && bits < 32 && value >> (bits - 1) == 1;
    if negative {
        value | (u32::MAX << bits)
    } else {
        value
    }
}

/// `a op b` from the definitions, in exact integers, reduced mod 2^32.
fn binary(op: BinOp, a: u32, b: u32) -> u32 {
    let (ua, ub) = (i128::from(a), i128::from(b));
    let (sa, sb) = (i128::from(a.cast_signed()), i128::from(b.cast_signed()));
    let shift = 1_i128 << (b % 32);
    let exact = match op {
        BinOp::Add => ua + ub,
        BinOp::Sub => ua - ub,
        BinOp::And => ua & ub,
        BinOp::Or => ua | ub,
        BinOp::Xor => ua ^ ub,
        BinOp::Shl => ua * shift,
        BinOp::Lshr => ua / shift,
        BinOp::Ashr => sa.div_euclid(shift),
        BinOp::Eq => i128::from(a == b),
        BinOp::LtU => i128::from(ua < ub),
        BinOp::LtS => i128::from(sa < sb),
        BinOp::Mul => ua * ub,
        BinOp::MulHiU => (ua * ub) >> 32,
        BinOp::MulHiS => (sa * sb) >> 32,
        BinOp::DivU => {
            if ub == 0 {
                0
            } else {
                ua / ub
            }
        }
        BinOp::DivS => {
            if sb == 0 {
                0
            } else {
                sa / sb
            }
        }
    };
    u32::try_from(exact.rem_euclid(1 << 32)).unwrap_or_default()
}
