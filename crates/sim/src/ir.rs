//! The IR: what an ISA lowers its instructions to and what an executor runs.
//!
//! A [`Unit`] is the instructions reached from one translation key by fall-through and direct branches, at most
//! [`MAX_INSTRUCTIONS`]. Each instruction has its address, length, static cost, and ops. Values are `u32`
//! temporaries, scoped to their instruction; slots are the words of the ISA's state, named by its [`Slot`] type. A
//! condition is "nonzero".
//!
//! The IR can't name the pc: an instruction that reads it gets a constant from its ISA, which knows the
//! instruction's address. The transfers give the next pc: [`Op::Branch`] to an instruction of the unit or to
//! [`Target::Next`], [`Op::Goto`] out of the unit, [`Op::Sync`] out of the unit and back to the core. A body that
//! ends without a transfer continues with the next instruction; the ops after a taken transfer don't run.
//!
//! The next instruction is the one at the instruction's next pc (its address plus its length): if the instruction
//! that follows in unit order is somewhere else, or there is none, the fall-through leaves the unit to the next pc.
//!
//! Only [`Unit::build`] makes a unit. Labels and values are handles that can't leave their unit and instruction, so
//! a built unit is well-formed by construction.
//!
//! ```
//! use sim::ir::{BinOp, Header, Unit, UnitFull};
//! use sim::time::Cycles1;
//! # #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
//! # enum R { R0 }
//! # impl sim::Slot for R {
//! #     const COUNT: usize = 1;
//! #     fn index(self) -> usize { self as usize }
//! # }
//! let one = Cycles1::ONE;
//! // A loop: r0 += 1 until r0 == 10, then fall through to 0x4.
//! let unit = Unit::build(Header { addr: 0x0, len: 2, cost: one }, |u, add| {
//!     let check = u.declare(Header { addr: 0x2, len: 2, cost: one })?;
//!     u.define(add, |i| {
//!         let r0 = i.get(R::R0);
//!         let k = i.constant(1);
//!         let sum = i.binary(BinOp::Add, r0, k);
//!         i.set(R::R0, sum);
//!     });
//!     u.define(check, |i| {
//!         let r0 = i.get(R::R0);
//!         let ten = i.constant(10);
//!         let done = i.binary(BinOp::Eq, r0, ten);
//!         i.branch_next(done);
//!         let again = i.constant(1);
//!         i.branch(again, add);
//!     });
//!     Ok::<(), UnitFull>(())
//! })?;
//! assert_eq!(unit.instructions()[0].falls_into(), Some(1));
//! assert_eq!(unit.instructions()[1].falls_into(), None);
//! assert_eq!(unit.instructions()[1].next_pc(), 0x4);
//! # Ok::<(), UnitFull>(())
//! ```

use core::marker::PhantomData;

use crate::Slot;
use crate::memory::{Align, Width};
use crate::time::Cycles1;

/// The most instructions of a unit.
pub const MAX_INSTRUCTIONS: usize = 64;

/// The two-operand ops. Shift amounts are taken mod 32; comparisons give 1 or 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BinOp {
    /// Wrapping sum.
    Add,
    /// Wrapping difference.
    Sub,
    /// Bitwise and.
    And,
    /// Bitwise or.
    Or,
    /// Bitwise exclusive or.
    Xor,
    /// Shift left by the amount mod 32.
    Shl,
    /// Logical shift right by the amount mod 32.
    Lshr,
    /// Arithmetic shift right by the amount mod 32.
    Ashr,
    /// 1 if equal.
    Eq,
    /// 1 if less, unsigned.
    LtU,
    /// 1 if less, signed.
    LtS,
    /// The low word of the product.
    Mul,
    /// The high word of the unsigned 64-bit product.
    MulHiU,
    /// The high word of the signed 64-bit product.
    MulHiS,
    /// The unsigned quotient; by zero: 0.
    DivU,
    /// The signed quotient, truncated toward zero; by zero: 0; `i32::MIN / -1`: `i32::MIN`.
    DivS,
}

/// How a load of fewer than 32 bits fills the upper bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Extend {
    /// With zeros.
    Zero,
    /// With the loaded value's top bit.
    Sign,
}

/// A temporary of an instruction: an index into its temporaries, below [`Instruction::temps`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Temp(usize);

impl Temp {
    /// The index of the temporary.
    #[must_use]
    pub const fn index(self) -> usize {
        self.0
    }
}

/// Where a branch goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The next instruction: see [`Instruction::falls_into`].
    Next,
    /// The instruction of the unit at this index.
    Instruction(usize),
}

/// One op of an instruction; `S` names the state words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op<S> {
    /// `dst = value`.
    Const {
        /// The result.
        dst: Temp,
        /// The constant.
        value: u32,
    },
    /// `dst = state[slot]`.
    Get {
        /// The result.
        dst: Temp,
        /// The state word.
        slot: S,
    },
    /// `state[slot] = src`.
    Set {
        /// The state word.
        slot: S,
        /// The value.
        src: Temp,
    },
    /// `dst = a op b`.
    Binary {
        /// The operation.
        op: BinOp,
        /// The result.
        dst: Temp,
        /// The first operand.
        a: Temp,
        /// The second operand.
        b: Temp,
    },
    /// `dst = if cond != 0 { a } else { b }`.
    Select {
        /// The result.
        dst: Temp,
        /// The condition.
        cond: Temp,
        /// The value if the condition holds.
        a: Temp,
        /// The value otherwise.
        b: Temp,
    },
    /// `dst = memory[addr]` of `width`, extended to 32 bits; a fault ends the instruction.
    Load {
        /// The result.
        dst: Temp,
        /// The address.
        addr: Temp,
        /// The width.
        width: Width,
        /// How the value is extended.
        extend: Extend,
        /// Whether the address is checked for alignment.
        align: Align,
    },
    /// `memory[addr] = value` of `width`; a fault ends the instruction.
    Store {
        /// The address.
        addr: Temp,
        /// The value; its low `width` bytes are stored.
        value: Temp,
        /// The width.
        width: Width,
        /// Whether the address is checked for alignment.
        align: Align,
    },
    /// Charges `amount` cycles on top of the instruction's static cost.
    Charge {
        /// The cycles.
        amount: Temp,
    },
    /// If `cond` holds, the instruction ends and the run continues at `target`.
    Branch {
        /// The condition.
        cond: Temp,
        /// Where the run continues.
        target: Target,
    },
    /// The instruction ends and the run leaves the unit to `pc`.
    Goto {
        /// The next pc.
        pc: Temp,
    },
    /// The instruction ends and the run leaves the unit to `pc` and returns to the core.
    Sync {
        /// The next pc.
        pc: Temp,
    },
}

/// Where an instruction is and what it costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Header {
    /// The address of the instruction.
    pub addr: u32,
    /// The length of the instruction in bytes.
    pub len: u32,
    /// The static cost of the instruction.
    pub cost: Cycles1,
}

/// An instruction of a unit: its header, its ops, and where it falls through to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instruction<S> {
    header: Header,
    ops: Vec<Op<S>>,
    temps: usize,
    falls_into: Option<usize>,
}

impl<S> Instruction<S> {
    /// The address of the instruction.
    #[must_use]
    pub const fn addr(&self) -> u32 {
        self.header.addr
    }

    /// The static cost of the instruction.
    #[must_use]
    pub const fn cost(&self) -> Cycles1 {
        self.header.cost
    }

    /// The next pc: the address after the instruction.
    #[must_use]
    pub const fn next_pc(&self) -> u32 {
        self.header.addr.wrapping_add(self.header.len)
    }

    /// The index of the next instruction, if the unit holds it: the one that follows in unit order, if it is at the
    /// next pc. Else the fall-through leaves the unit to the next pc.
    #[must_use]
    pub const fn falls_into(&self) -> Option<usize> {
        self.falls_into
    }

    /// The ops in program order.
    #[must_use]
    pub fn ops(&self) -> &[Op<S>] {
        &self.ops
    }

    /// The number of temporaries of the instruction.
    #[must_use]
    pub const fn temps(&self) -> usize {
        self.temps
    }
}

/// The instructions reached from one translation key: at least one, at most [`MAX_INSTRUCTIONS`]. The first one is
/// the entry. `S` names the state words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit<S> {
    instructions: Vec<Instruction<S>>,
    temps: usize,
}

/// The builder holds [`MAX_INSTRUCTIONS`] instructions already.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("a unit holds at most {MAX_INSTRUCTIONS} instructions")]
pub struct UnitFull;

/// The marker that ties a handle to one builder: invariant, so a handle of another builder doesn't fit.
type Brand<'a> = PhantomData<fn(&'a ()) -> &'a ()>;

impl<S: Slot> Unit<S> {
    /// Builds a unit whose entry is the instruction `first`. `f` gets the builder and the entry's label; it declares
    /// the unit's other instructions in order and defines their bodies.
    ///
    /// # Errors
    /// The error of `f`.
    pub fn build<E>(
        first: Header,
        f: impl for<'u> FnOnce(&mut UnitBuilder<'u, S>, Label<'u>) -> Result<(), E>,
    ) -> Result<Self, E> {
        let mut builder = UnitBuilder {
            instructions: Vec::new(),
            brand: PhantomData,
        };
        let entry = builder.push(first);
        f(&mut builder, entry).map(|()| {
            let mut instructions = builder.instructions;
            let starts: Vec<u32> = instructions.iter().map(Instruction::addr).collect();
            for (index, instruction) in instructions.iter_mut().enumerate() {
                let next = index + 1;
                instruction.falls_into =
                    (starts.get(next) == Some(&instruction.next_pc())).then_some(next);
            }
            let temps = instructions
                .iter()
                .map(Instruction::temps)
                .max()
                .unwrap_or_default();
            Self {
                instructions,
                temps,
            }
        })
    }
}

impl<S> Unit<S> {
    /// The instructions in unit order.
    #[must_use]
    pub fn instructions(&self) -> &[Instruction<S>] {
        &self.instructions
    }

    /// The most temporaries of one of its instructions.
    #[must_use]
    pub const fn temps(&self) -> usize {
        self.temps
    }
}

/// Declares the instructions of a unit and defines their bodies.
#[derive(Debug)]
pub struct UnitBuilder<'u, S> {
    instructions: Vec<Instruction<S>>,
    brand: Brand<'u>,
}

/// An instruction of the unit under construction.
#[derive(Clone, Copy, Debug)]
pub struct Label<'u> {
    index: usize,
    brand: Brand<'u>,
}

impl<'u, S: Slot> UnitBuilder<'u, S> {
    /// Declares the next instruction of the unit, with an empty body.
    ///
    /// # Errors
    /// [`UnitFull`] if the unit holds [`MAX_INSTRUCTIONS`] already.
    pub fn declare(&mut self, header: Header) -> Result<Label<'u>, UnitFull> {
        if self.instructions.len() == MAX_INSTRUCTIONS {
            return Err(UnitFull);
        }
        Ok(self.push(header))
    }

    fn push(&mut self, header: Header) -> Label<'u> {
        self.instructions.push(Instruction {
            header,
            ops: Vec::new(),
            temps: 0,
            falls_into: None,
        });
        Label {
            index: self.instructions.len() - 1,
            brand: PhantomData,
        }
    }

    /// Appends the ops `body` emits to the instruction `label`. Its values stay inside `body`.
    pub fn define<R>(
        &mut self,
        label: Label<'u>,
        body: impl for<'t> FnOnce(&mut InstrBuilder<'u, 't, S>) -> R,
    ) -> R {
        let instruction = &mut self.instructions[label.index];
        let mut builder = InstrBuilder {
            ops: core::mem::take(&mut instruction.ops),
            temps: instruction.temps,
            unit: PhantomData,
            instr: PhantomData,
        };
        let result = body(&mut builder);
        instruction.ops = builder.ops;
        instruction.temps = builder.temps;
        result
    }
}

/// A value of the instruction under construction.
#[derive(Clone, Copy, Debug)]
pub struct Value<'t> {
    temp: Temp,
    brand: Brand<'t>,
}

/// Emits the ops of one instruction.
#[derive(Debug)]
pub struct InstrBuilder<'u, 't, S> {
    ops: Vec<Op<S>>,
    temps: usize,
    unit: Brand<'u>,
    instr: Brand<'t>,
}

impl<'u, 't, S: Slot> InstrBuilder<'u, 't, S> {
    fn value(&mut self, op: impl FnOnce(Temp) -> Op<S>) -> Value<'t> {
        let temp = Temp(self.temps);
        self.temps += 1;
        self.ops.push(op(temp));
        Value {
            temp,
            brand: PhantomData,
        }
    }

    /// The constant `value`.
    pub fn constant(&mut self, value: u32) -> Value<'t> {
        self.value(|dst| Op::Const { dst, value })
    }

    /// The state word `slot`.
    pub fn get(&mut self, slot: S) -> Value<'t> {
        self.value(|dst| Op::Get { dst, slot })
    }

    /// Writes `value` into the state word `slot`.
    pub fn set(&mut self, slot: S, value: Value<'t>) {
        self.ops.push(Op::Set {
            slot,
            src: value.temp,
        });
    }

    /// `a op b`.
    pub fn binary(&mut self, op: BinOp, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.value(|dst| Op::Binary {
            op,
            dst,
            a: a.temp,
            b: b.temp,
        })
    }

    /// `a` if `cond` is nonzero, else `b`.
    pub fn select(&mut self, cond: Value<'t>, a: Value<'t>, b: Value<'t>) -> Value<'t> {
        self.value(|dst| Op::Select {
            dst,
            cond: cond.temp,
            a: a.temp,
            b: b.temp,
        })
    }

    /// The memory value of `width` at `addr`, extended by `extend`.
    pub fn load(
        &mut self,
        addr: Value<'t>,
        width: Width,
        extend: Extend,
        align: Align,
    ) -> Value<'t> {
        self.value(|dst| Op::Load {
            dst,
            addr: addr.temp,
            width,
            extend,
            align,
        })
    }

    /// Stores the low `width` bytes of `value` at `addr`.
    pub fn store(&mut self, addr: Value<'t>, value: Value<'t>, width: Width, align: Align) {
        self.ops.push(Op::Store {
            addr: addr.temp,
            value: value.temp,
            width,
            align,
        });
    }

    /// Charges `amount` cycles.
    pub fn charge(&mut self, amount: Value<'t>) {
        self.ops.push(Op::Charge {
            amount: amount.temp,
        });
    }

    /// If `cond` holds, continues at the instruction `label`.
    pub fn branch(&mut self, cond: Value<'t>, label: Label<'u>) {
        self.ops.push(Op::Branch {
            cond: cond.temp,
            target: Target::Instruction(label.index),
        });
    }

    /// If `cond` holds, continues at the next instruction.
    pub fn branch_next(&mut self, cond: Value<'t>) {
        self.ops.push(Op::Branch {
            cond: cond.temp,
            target: Target::Next,
        });
    }

    /// Leaves the unit to `pc`.
    pub fn goto(&mut self, pc: Value<'t>) {
        self.ops.push(Op::Goto { pc: pc.temp });
    }

    /// Leaves the unit to `pc` and returns to the core.
    pub fn sync(&mut self, pc: Value<'t>) {
        self.ops.push(Op::Sync { pc: pc.temp });
    }
}
