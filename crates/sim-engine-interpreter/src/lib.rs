//! The interpreter: the first executor. It translates each unit once, keeps it in its translation cache, and walks
//! its IR ops. Its steady state allocates nothing.
//!
//! ```
//! use sim::conformance::{cases, check_case};
//! use sim_engine_interpreter::Interpreter;
//!
//! let (case, expected) = &cases()[0];
//! assert_eq!(check_case(case, expected, Interpreter::new), Ok(()));
//! ```

#![forbid(unsafe_code)]

use sim::ir::{BinOp, Extend, Instruction, Op, Target, Unit};
use sim::memory::{Fault, Width};
use sim::time::CycleCount;
use sim::{Core, Executor, Isa, RunEnd, TranslationCache};

/// The interpreter of the ISA `I`: its translations and the temporaries of the instruction it runs.
#[derive(Debug)]
pub struct Interpreter<I: Isa> {
    cache: TranslationCache<I::TranslationKey, Unit<I::Slot>>,
    temps: Vec<u32>,
}

impl<I: Isa> Interpreter<I> {
    /// An interpreter without translations.
    #[must_use]
    pub fn new() -> Self {
        Self {
            cache: TranslationCache::new(),
            temps: Vec::new(),
        }
    }
}

impl<I: Isa> Default for Interpreter<I> {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: Isa> Executor<I> for Interpreter<I> {
    fn run(&mut self, core: &mut Core<I>) -> RunEnd {
        while core.budget.has_time() {
            let key = I::translation_key(&core.state);
            let unit = match self
                .cache
                .get_or_translate(key, || core.isa.translate(&core.address_space, key))
            {
                Ok(unit) => unit,
                Err(fault) => {
                    return RunEnd::Fault {
                        pc: core.state.pc(),
                        fault,
                    };
                }
            };
            if self.temps.len() < unit.temps() {
                self.temps.resize(unit.temps(), 0);
            }
            if let Some(end) = run_unit(unit, &mut self.temps, core) {
                return end;
            }
        }
        RunEnd::BudgetSpent
    }
}

/// What an instruction's ops lead to.
enum Flow {
    To(Target),
    Out(u32),
    Sync(u32),
}

/// Runs `unit` from its entry until it leaves, the budget is spent, or a fault; `None` if it left by a goto or a
/// fall-through with budget left. Sets the pc whenever it stops.
fn run_unit<I: Isa>(unit: &Unit<I::Slot>, temps: &mut [u32], core: &mut Core<I>) -> Option<RunEnd> {
    let instructions = unit.instructions();
    let mut index = 0;
    loop {
        let instruction = &instructions[index];
        if !core.budget.has_time() {
            core.state.set_pc(instruction.addr());
            return Some(RunEnd::BudgetSpent);
        }
        let flow = match run_instruction(instruction, temps, core) {
            Ok(flow) => flow,
            Err(fault) => {
                core.state.set_pc(instruction.addr());
                return Some(RunEnd::Fault {
                    pc: instruction.addr(),
                    fault,
                });
            }
        };
        index = match flow {
            Flow::To(Target::Instruction(target)) => target,
            Flow::To(Target::Next) => match instruction.falls_into() {
                Some(next) => next,
                None => return leave(core, instruction.next_pc(), None),
            },
            Flow::Out(pc) => return leave(core, pc, None),
            Flow::Sync(pc) => return leave(core, pc, Some(RunEnd::Sync)),
        };
    }
}

fn leave<I: Isa>(core: &mut Core<I>, pc: u32, end: Option<RunEnd>) -> Option<RunEnd> {
    core.state.set_pc(pc);
    end
}

/// Runs the ops of `instruction` and charges its cost; a fault charges nothing.
fn run_instruction<I: Isa>(
    instruction: &Instruction<I::Slot>,
    t: &mut [u32],
    core: &mut Core<I>,
) -> Result<Flow, Fault> {
    let mut charged = CycleCount::from(instruction.cost());
    let mut flow = Flow::To(Target::Next);
    for op in instruction.ops() {
        match *op {
            Op::Const { dst, value } => t[dst.index()] = value,
            Op::Get { dst, slot } => t[dst.index()] = core.state[slot],
            Op::Set { slot, src } => core.state[slot] = t[src.index()],
            Op::Binary { op, dst, a, b } => t[dst.index()] = binary(op, t[a.index()], t[b.index()]),
            Op::Select { dst, cond, a, b } => {
                t[dst.index()] = t[if t[cond.index()] != 0 { a } else { b }.index()];
            }
            Op::Load {
                dst,
                addr,
                width,
                extend,
                align,
            } => {
                let raw = core.address_space.read(t[addr.index()], width, align)?;
                t[dst.index()] = if extend == Extend::Sign {
                    sign_extend(raw, width)
                } else {
                    raw
                };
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
                charged = charged + CycleCount::new(u64::from(t[amount.index()]));
            }
            Op::Branch { cond, target } if t[cond.index()] != 0 => {
                flow = Flow::To(target);
                break;
            }
            Op::Branch { .. } => {}
            Op::Goto { pc } => {
                flow = Flow::Out(t[pc.index()]);
                break;
            }
            Op::Sync { pc } => {
                flow = Flow::Sync(t[pc.index()]);
                break;
            }
        }
    }
    core.budget.charge(charged);
    Ok(flow)
}

fn sign_extend(value: u32, width: Width) -> u32 {
    let unused = 32 - 8 * width.bytes();
    ((value << unused).cast_signed() >> unused).cast_unsigned()
}

fn binary(op: BinOp, a: u32, b: u32) -> u32 {
    match op {
        BinOp::Add => a.wrapping_add(b),
        BinOp::Sub => a.wrapping_sub(b),
        BinOp::And => a & b,
        BinOp::Or => a | b,
        BinOp::Xor => a ^ b,
        BinOp::Shl => a << (b & 31),
        BinOp::Lshr => a >> (b & 31),
        BinOp::Ashr => (a.cast_signed() >> (b & 31)).cast_unsigned(),
        BinOp::Eq => u32::from(a == b),
        BinOp::LtU => u32::from(a < b),
        BinOp::LtS => u32::from(a.cast_signed() < b.cast_signed()),
        BinOp::Mul => a.wrapping_mul(b),
        BinOp::MulHiU => high(u64::from(a) * u64::from(b)),
        BinOp::MulHiS => {
            high((i64::from(a.cast_signed()) * i64::from(b.cast_signed())).cast_unsigned())
        }
        BinOp::DivU => a.checked_div(b).unwrap_or(0),
        BinOp::DivS if b == 0 => 0,
        BinOp::DivS => a
            .cast_signed()
            .wrapping_div(b.cast_signed())
            .cast_unsigned(),
    }
}

/// The high word of a 64-bit product.
fn high(product: u64) -> u32 {
    (product >> 32) as u32
}
