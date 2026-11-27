//! The test ISA: hand-written IR, one table entry per instruction.
//!
//! An instruction is a word in a read-only region; its low half names a table entry in mode 0, its high half in
//! mode 1 (bit 0 of the `Mode` slot), and an entry past the table is a nop. The translation key is the pc and the
//! mode. A unit takes the words from the key's pc on, 4 bytes each, and after a `Jump` the words from its target on,
//! until the builder is full, a fetch faults, a `Jump` goes to an instruction the unit holds, or an instruction ends
//! the unit: one whose last transfer is a `Goto` or a `Sync`, or one that sets the mode. So the unit's instructions
//! are adjacent except after a `Jump`, where the next pc isn't the next instruction in unit order.

use crate::exec::Isa;
use crate::ir::{BinOp, Extend, Header, InstrBuilder, Label, Unit, UnitBuilder, Value};
use crate::memory::{Align, Code, Fault, Width};
use crate::state::{CoreState, Slot};
use crate::time::Cycles1;

/// The state words of the test ISA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TestSlot {
    /// Bit 0 selects the half of an instruction word that decodes.
    Mode,
    /// A general register.
    R0,
    /// A general register.
    R1,
    /// A general register.
    R2,
    /// A general register.
    R3,
}

impl TestSlot {
    /// Every slot, in index order.
    pub const ALL: [Self; 5] = [Self::Mode, Self::R0, Self::R1, Self::R2, Self::R3];
}

impl Slot for TestSlot {
    const COUNT: usize = 5;

    fn index(self) -> usize {
        self as usize
    }
}

/// One op of a test instruction. A value operand is the index of an earlier value of the instruction: the steps
/// `Const`, `Pc`, `Get`, `Binary`, `Select`, and `Load` make one each, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// A constant.
    Const(u32),
    /// The instruction's own address: the constant the ISA emits for a read of the pc.
    Pc,
    /// A state word.
    Get(TestSlot),
    /// Writes a value into a state word.
    Set(TestSlot, usize),
    /// `a op b`.
    Binary(BinOp, usize, usize),
    /// `cond ? a : b`.
    Select(usize, usize, usize),
    /// Loads from the address.
    Load(usize, Width, Extend, Align),
    /// Stores the second value at the first's address.
    Store(usize, usize, Width, Align),
    /// Charges the value in cycles.
    Charge(usize),
    /// If the value holds, the instruction ends and the next one follows.
    BranchNext(usize),
    /// If the value holds, the run continues at the address; the instruction ends either way.
    BranchTo(usize, u32),
    /// The run continues at the address, and so does the unit; the instruction ends.
    Jump(u32),
    /// The run continues at the value; the instruction ends.
    Goto(usize),
    /// The run continues at the value, back at the core; the instruction ends.
    Sync(usize),
}

impl Step {
    /// Whether the instruction ends here, whatever the values.
    const fn ends_instruction(self) -> bool {
        matches!(
            self,
            Self::BranchTo(..) | Self::Jump(_) | Self::Goto(_) | Self::Sync(_)
        )
    }
}

/// A table entry: the static cost and the steps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TestInstruction {
    /// The static cost.
    pub cost: Cycles1,
    /// The steps; those after the first that ends the instruction are dropped.
    pub steps: Vec<Step>,
}

impl TestInstruction {
    /// The steps that run: up to the first that ends the instruction.
    fn steps(&self) -> &[Step] {
        let end = self
            .steps
            .iter()
            .position(|s| s.ends_instruction())
            .map_or(self.steps.len(), |i| i + 1);
        &self.steps[..end]
    }

    fn sets_mode(&self) -> bool {
        self.steps()
            .iter()
            .any(|s| matches!(s, Step::Set(TestSlot::Mode, _)))
    }

    /// Whether the unit ends after this instruction.
    fn ends_unit(&self) -> bool {
        self.sets_mode() || matches!(self.steps().last(), Some(Step::Goto(_) | Step::Sync(_)))
    }

    /// Where the unit goes on after this instruction at `addr`: the jump's target, else the next word.
    fn unit_goes_on(&self, addr: u32) -> u32 {
        match self.steps().last() {
            Some(&Step::Jump(target)) => target,
            _ => addr.wrapping_add(LEN),
        }
    }
}

/// The test ISA: its instruction table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TestIsa {
    /// The entries the instruction words name.
    pub table: Vec<TestInstruction>,
}

/// The translation key of the test ISA.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TestKey {
    /// The pc.
    pub pc: u32,
    /// Bit 0 of the `Mode` slot.
    pub mode: u32,
}

/// The nop an entry past the table decodes to.
static NOP: TestInstruction = TestInstruction {
    cost: Cycles1::ONE,
    steps: Vec::new(),
};

/// The length of every test instruction.
const LEN: u32 = 4;

impl TestIsa {
    fn decode(&self, code: &impl Code, pc: u32, mode: u32) -> Result<&TestInstruction, Fault> {
        let word = code.fetch(pc, Width::W32)?;
        let index = if mode == 0 { word & 0xFFFF } else { word >> 16 };
        Ok(self.table.get(index as usize).unwrap_or(&NOP))
    }
}

impl Isa for TestIsa {
    type Slot = TestSlot;
    type TranslationKey = TestKey;
    /// A test instruction's class is its cycles.
    type CostClass = Cycles1;

    fn translation_key(state: &CoreState<TestSlot>) -> TestKey {
        TestKey {
            pc: state.pc(),
            mode: state[TestSlot::Mode] & 1,
        }
    }

    fn translate(&self, code: &impl Code, key: TestKey) -> Result<Unit<TestSlot>, Fault> {
        let first = self.decode(code, key.pc, key.mode)?;
        Unit::build(header(key.pc, first), |u, entry| {
            let decoded = self.declare_rest(u, code, key.mode, (key.pc, entry, first));
            define_all(u, &decoded);
            Ok(())
        })
    }
}

/// Defines the body of every declared instruction. An instruction that sets the mode branches only out of the unit.
fn define_all<'u>(u: &mut UnitBuilder<'u, TestSlot>, decoded: &[Decoded<'u, '_>]) {
    let labels: Vec<_> = decoded
        .iter()
        .map(|&(addr, label, _)| (addr, label))
        .collect();
    for &(addr, label, instruction) in decoded {
        let in_unit = if instruction.sets_mode() {
            &[][..]
        } else {
            &labels[..]
        };
        u.define(label, |i| lower(i, instruction, addr, in_unit));
    }
}

/// An instruction of a unit under construction: its address, label, and table entry.
type Decoded<'u, 'a> = (u32, Label<'u>, &'a TestInstruction);

impl TestIsa {
    /// Declares the instructions after `first` until the builder is full, a fetch faults, the unit holds the next
    /// address already, or an instruction ends the unit.
    fn declare_rest<'u, 'a>(
        &'a self,
        u: &mut UnitBuilder<'u, TestSlot>,
        code: &impl Code,
        mode: u32,
        first: Decoded<'u, 'a>,
    ) -> Vec<Decoded<'u, 'a>> {
        let mut decoded = vec![first];
        let (mut pc, _, mut last) = first;
        while !last.ends_unit() {
            pc = last.unit_goes_on(pc);
            if decoded.iter().any(|&(addr, _, _)| addr == pc) {
                break;
            }
            let Ok(next) = self.decode(code, pc, mode) else {
                break;
            };
            let Ok(label) = u.declare(header(pc, next)) else {
                break;
            };
            decoded.push((pc, label, next));
            last = next;
        }
        decoded
    }
}

fn header(addr: u32, instruction: &TestInstruction) -> Header {
    Header {
        addr,
        len: LEN,
        cost: instruction.cost,
    }
}

/// Emits the steps of `instruction` at `addr`; `in_unit` holds the instructions a branch may go to.
fn lower<'u>(
    i: &mut InstrBuilder<'u, '_, TestSlot>,
    instruction: &TestInstruction,
    addr: u32,
    in_unit: &[(u32, Label<'u>)],
) {
    let mut values = Vec::new();
    for &step in instruction.steps() {
        if let Some(value) = lower_step(i, step, &values, addr, in_unit) {
            values.push(value);
        }
    }
}

fn lower_step<'u, 't>(
    i: &mut InstrBuilder<'u, 't, TestSlot>,
    step: Step,
    v: &[Value<'t>],
    addr: u32,
    in_unit: &[(u32, Label<'u>)],
) -> Option<Value<'t>> {
    match step {
        Step::Const(value) => return Some(i.constant(value)),
        Step::Pc => return Some(i.constant(addr)),
        Step::Get(slot) => return Some(i.get(slot)),
        Step::Binary(op, lhs, rhs) => return Some(i.binary(op, v[lhs], v[rhs])),
        Step::Select(cond, yes, no) => return Some(i.select(v[cond], v[yes], v[no])),
        Step::Load(at, width, extend, align) => return Some(i.load(v[at], width, extend, align)),
        Step::Set(slot, value) => i.set(slot, v[value]),
        Step::Store(at, value, width, align) => i.store(v[at], v[value], width, align),
        Step::Charge(amount) => i.charge(v[amount]),
        Step::BranchNext(cond) => i.branch_next(v[cond]),
        Step::BranchTo(cond, target) => branch_to(i, v[cond], target, addr, in_unit),
        Step::Jump(target) => {
            let always = i.constant(1);
            branch_to(i, always, target, addr, in_unit);
        }
        Step::Goto(pc) => i.goto(v[pc]),
        Step::Sync(pc) => i.sync(v[pc]),
    }
    None
}

/// A branch to `target`: to its label if the unit holds it, else out of the unit, to the target or the next pc.
fn branch_to<'u, 't>(
    i: &mut InstrBuilder<'u, 't, TestSlot>,
    cond: Value<'t>,
    target: u32,
    addr: u32,
    in_unit: &[(u32, Label<'u>)],
) {
    if let Some(&(_, label)) = in_unit.iter().find(|&&(a, _)| a == target) {
        i.branch(cond, label);
    } else {
        let taken = i.constant(target);
        let next = i.constant(addr.wrapping_add(LEN));
        let pc = i.select(cond, taken, next);
        i.goto(pc);
    }
}
