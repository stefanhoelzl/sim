//! The reference evaluator of the description IR: test-only, a second evaluator beside the backend. It runs a
//! record through its ISA's `step` on a state and an address space, one pass over the nodes, an untaken branch
//! skipped in one step.

use crate::desc::__private::{BinOp, Node, Op, Record};
use crate::desc::{Decoded, Isa};
use crate::memory::{AddressSpace, Fault};

/// The inputs of the nodes an evaluation runs: the instance's argument words, the root's value inputs, and its IR
/// arguments.
#[derive(Clone, Copy, Debug)]
pub struct Inputs<'a> {
    /// The argument words the `Arg` nodes read.
    pub args: &'a [u32],
    /// The value inputs the `Input` nodes read.
    pub inputs: &'a [u32],
    /// The IR arguments the `Call` nodes run.
    pub arguments: &'a [&'a [Node]],
}

/// Why an evaluation ended before its last node. The state writes before it stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// A load or a store faulted.
    Fault(Fault),
    /// The IR raised the ISA's exception kind of this word.
    Raise(u32),
    /// An UNPREDICTABLE instance ran: the caller resolves it.
    Unpredictable,
}

/// Runs `decoded`, `length` bytes long, through the ISA's `step` on `state` (the words of `I::State`) and `memory`.
///
/// The step's IR argument is the record's operation, or for a rejected decode its built-in operation,
/// [`Decode::operation`](crate::desc::Decode::operation). A step that stops early (a fault, a raise, or an
/// unpredictable instance) ends with the pc, [`Isa::PC`], set back to the instruction's address, the pc it started
/// at.
///
/// # Errors
/// The [`Stop`] that ended the step early.
pub fn evaluate<I: Isa>(
    decoded: &Decoded<Record<I>>,
    length: u32,
    state: &mut [u32],
    memory: &mut AddressSpace,
) -> Result<(), Stop> {
    let built_in;
    let (operation, args): (&[Node], &[u32]) = match decoded {
        Ok(record) => (record.entry().operation().nodes(), record.args()),
        Err(decode) => {
            built_in = decode.operation::<I>();
            (&built_in, &[])
        }
    };
    let inputs = Inputs {
        args,
        inputs: &[length],
        arguments: &[operation],
    };
    let address = state[I::PC.index()];
    evaluate_nodes(I::STEP.nodes(), &inputs, state, memory)
        .map(|_| ())
        .inspect_err(|_| state[I::PC.index()] = address)
}

/// Runs `nodes` with `inputs` on `state` and `memory`; the value of each node, 0 for a node without one.
///
/// # Errors
/// The [`Stop`] that ended the nodes early.
pub fn evaluate_nodes(
    nodes: &[Node],
    inputs: &Inputs<'_>,
    state: &mut [u32],
    memory: &mut AddressSpace,
) -> Result<Vec<u32>, Stop> {
    let mut values = vec![0; nodes.len()];
    let mut i = 0;
    while i < nodes.len() {
        let n = nodes[i];
        i = match n.op {
            Op::If if values[usize::from(n.a)] == 0 => usize::from(n.c),
            Op::Else => usize::from(n.c),
            Op::VarSet => {
                values[usize::from(n.a)] = values[usize::from(n.b)];
                i
            }
            Op::Call(argument) => {
                evaluate_nodes(
                    inputs.arguments[usize::from(argument)],
                    inputs,
                    state,
                    memory,
                )?;
                i
            }
            _ => {
                values[i] = execute(n, &values, inputs, (state, memory))?;
                i
            }
        } + 1;
    }
    Ok(values)
}

/// The mask of a node's width.
fn mask(width: u8) -> u32 {
    u32::MAX.checked_shr(32 - u32::from(width)).unwrap_or(0)
}

/// Runs node `n` on the values so far; its value, 0 for a node without one.
fn execute(
    n: Node,
    v: &[u32],
    inputs: &Inputs<'_>,
    (state, memory): (&mut [u32], &mut AddressSpace),
) -> Result<u32, Stop> {
    let [first, second, third] = [n.a, n.b, n.c].map(|operand| v[usize::from(operand)]);
    let value = match n.op {
        Op::Const(k) => k,
        Op::Arg(k) => inputs.args[usize::from(k)],
        Op::Input(k) => inputs.inputs[usize::from(k)],
        Op::Get(slot) => state[usize::from(slot)],
        Op::GetRegister(base) => state[usize::from(base) + first as usize],
        Op::Binary(op) => binary(op, first, second) & mask(n.width),
        Op::Not => !first & mask(n.width),
        Op::Select => {
            if first == 0 {
                third
            } else {
                second
            }
        }
        Op::Load(width, align) => memory.read(first, width, align).map_err(Stop::Fault)?,
        Op::VarGet => first,
        _ => return effect(n, v, (state, memory)),
    };
    Ok(value)
}

/// Runs node `n`, which has no value.
fn effect(
    n: Node,
    v: &[u32],
    (state, memory): (&mut [u32], &mut AddressSpace),
) -> Result<u32, Stop> {
    let (first, second) = (v[usize::from(n.a)], v[usize::from(n.b)]);
    match n.op {
        Op::Set(slot) => state[usize::from(slot)] = first,
        Op::SetRegister(base) => state[usize::from(base) + first as usize] = second,
        Op::Store(width, align) => memory
            .write(first, width, second, align)
            .map_err(Stop::Fault)?,
        Op::Raise => return Err(Stop::Raise(first)),
        Op::Unpredictable => return Err(Stop::Unpredictable),
        // `If` (taken), `EndIf`, and `Var` do nothing.
        _ => {}
    }
    Ok(0)
}

/// `x op y` from the op's definition, before the mask of its width.
fn binary(op: BinOp, x: u32, y: u32) -> u32 {
    let (sx, sy) = (x.cast_signed(), y.cast_signed());
    match op {
        BinOp::Add => x.wrapping_add(y),
        BinOp::Sub => x.wrapping_sub(y),
        BinOp::Mul => x.wrapping_mul(y),
        BinOp::MulHighUnsigned => u32::try_from((u64::from(x) * u64::from(y)) >> 32).unwrap_or(0),
        BinOp::MulHighSigned => i32::try_from((i64::from(sx) * i64::from(sy)) >> 32)
            .unwrap_or(0)
            .cast_unsigned(),
        BinOp::DivUnsigned => x.checked_div(y).unwrap_or(0),
        BinOp::DivSigned => sx
            .checked_div(sy)
            .map_or_else(|| if sy == 0 { 0 } else { x }, i32::cast_unsigned),
        BinOp::And => x & y,
        BinOp::Or => x | y,
        BinOp::Xor => x ^ y,
        BinOp::Shl => x.checked_shl(y).unwrap_or(0),
        BinOp::Shr => x.checked_shr(y).unwrap_or(0),
        BinOp::Asr => sx.checked_shr(y).unwrap_or(sx >> 31).cast_unsigned(),
        BinOp::Eq => u32::from(x == y),
        BinOp::Ne => u32::from(x != y),
        BinOp::Less => u32::from(x < y),
        BinOp::LessEqual => u32::from(x <= y),
        BinOp::LessSigned => u32::from(sx < sy),
    }
}
