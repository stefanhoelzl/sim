//! The conformance suite on a described test ISA.
//!
//! It holds the IR suite's cases, each a program of instructions that do what its instructions did, with the same
//! expected outcomes; a run loop of the reference evaluator, one instruction a cycle; and the checks of one run
//! against a case's expected outcome and of a run split at every cycle against the run in one piece.
//!
//! The cases that need an instruction's cost, a charge, or a sync wait for the handler tier, which brings them
//! (specs/planned/handler-tier/README.md, feature 3).

mod cases;
mod isa;

pub use cases::{BINARY, cases};
pub use isa::{
    CONSTANTS, MISSING, OUT, TABLES, TestException, TestIsa, TestOp, TestState, constant, constants,
};

use super::evaluate::{Stop, evaluate};
use super::{CODE_BASE, DATA_BASE, Mismatch, first_difference, memory_difference};
use crate::CycleBudget;
use crate::desc::{CoreState, Isa, Slot, Word};
use crate::memory::{
    Access, AddressSpace, AddressSpaceBuilder, Align, Code, Fault, RegionError, Width,
};
use crate::time::{CycleAt, CycleCount};

/// Why a run of the test ISA ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// The budget reached the deadline at an instruction boundary; the pc is the next instruction.
    BudgetSpent,
    /// The instruction at `pc`, or its fetch, faulted; its state writes before the fault stay.
    Fault {
        /// The address of the instruction.
        pc: u32,
        /// The fault.
        fault: Fault,
    },
    /// The instruction at `pc` is UNDEFINED.
    Undefined {
        /// The address of the instruction.
        pc: u32,
    },
    /// The instruction at `pc` is UNPREDICTABLE.
    Unpredictable {
        /// The address of the instruction.
        pc: u32,
    },
}

/// A program of the test ISA and how long it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// What the case checks.
    pub name: String,
    /// The instructions from [`CODE_BASE`] on, each `hw1 << 16 | hw2`, the first halfword at the lower address.
    pub code: Vec<u32>,
    /// The initial data from [`DATA_BASE`] on.
    pub data: Vec<u8>,
    /// The initial state words other than 0; the pc starts at [`CODE_BASE`].
    pub registers: Vec<(Slot<Word>, u32)>,
    /// The end of the run.
    pub deadline: CycleAt,
}

/// What a case gives in one run to its deadline, worked out by hand, not by running code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// The run's end and the cycle it ends at.
    pub runs: Vec<(End, u64)>,
    /// The pc at the end.
    pub pc: u32,
    /// State words at the end; the others aren't checked.
    pub registers: Vec<(Slot<Word>, u32)>,
    /// Memory words at the end, by address; the others aren't checked.
    pub words: Vec<(u32, u32)>,
}

/// The state, the memory, and the budget a case runs on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    /// The words of [`TestState`].
    pub state: Vec<u32>,
    /// The memory.
    pub address_space: AddressSpace,
    /// The now and the deadline.
    pub budget: CycleBudget,
}

impl Case {
    /// The machine at the start of the case, with the budget of a run to its deadline.
    ///
    /// # Errors
    /// The [`RegionError`] of code or data that doesn't fit the address space.
    pub fn machine(&self) -> Result<Machine, RegionError> {
        let code = self
            .code
            .iter()
            .flat_map(|&insn| {
                let [lo2, hi2, lo1, hi1] = insn.to_le_bytes();
                [lo1, hi1, lo2, hi2]
            })
            .collect();
        let mut builder = AddressSpaceBuilder::new();
        builder
            .region(CODE_BASE, Access::ReadOnly, code)
            .and_then(|b| b.region(DATA_BASE, Access::ReadWrite, self.data.clone()))?;
        let mut state = vec![0; TestState::SLOTS];
        for &(slot, value) in &self.registers {
            state[slot.index()] = value;
        }
        state[TestIsa::PC.index()] = CODE_BASE;
        Ok(Machine {
            state,
            address_space: builder.build(),
            budget: CycleBudget::new(self.deadline),
        })
    }
}

/// Runs `machine` from its pc on the reference evaluator, one instruction a cycle, until its budget is spent, an
/// instruction faults, or one is UNDEFINED or UNPREDICTABLE.
pub fn run(machine: &mut Machine) -> End {
    loop {
        if !machine.budget.has_time() {
            return End::BudgetSpent;
        }
        let pc = machine.state[TestIsa::PC.index()];
        let fetch = |addr: u32| {
            machine.address_space.fetch(addr, Width::W16).map(|h| {
                let [low, high, ..] = h.to_le_bytes();
                u16::from_le_bytes([low, high])
            })
        };
        let (hw1, hw2) = match (fetch(pc), fetch(pc.wrapping_add(2))) {
            (Ok(hw1), Ok(hw2)) => (hw1, hw2),
            (Err(fault), _) | (_, Err(fault)) => return End::Fault { pc, fault },
        };
        let decoded = TABLES.decode32(hw1, hw2);
        match evaluate(&decoded, 4, &mut machine.state, &mut machine.address_space) {
            Ok(()) => machine.budget.charge(CycleCount::new(1)),
            Err(Stop::Fault(fault)) => return End::Fault { pc, fault },
            Err(Stop::Raise(_)) => return End::Undefined { pc },
            Err(Stop::Unpredictable) => return End::Unpredictable { pc },
        }
    }
}

/// The machine of `case` at its start.
fn start(case: &Case) -> Result<Machine, Mismatch> {
    case.machine()
        .map_err(|e| Mismatch(format!("{}: {e}", case.name)))
}

/// Each run's end and the cycle it ended at, a run per deadline until one ends otherwise than by the budget.
fn drive(machine: &mut Machine, deadlines: &[CycleAt]) -> Vec<(End, CycleAt)> {
    let mut runs = Vec::new();
    for &deadline in deadlines {
        machine.budget.set_deadline(deadline);
        let end = run(machine);
        runs.push((end, machine.budget.now()));
        if end != End::BudgetSpent {
            break;
        }
    }
    runs
}

/// Runs `case` once to its deadline and compares the outcome with `expected`.
///
/// # Errors
/// The first [`Mismatch`]: the case's name and the first divergence from `expected`.
pub fn check_expected(case: &Case, expected: &Expected) -> Result<(), Mismatch> {
    let mut machine = start(case)?;
    let runs = drive(&mut machine, &[case.deadline]);
    let expected_runs: Vec<_> = expected
        .runs
        .iter()
        .map(|&(end, cycle)| (end, CycleAt::new(cycle)))
        .collect();
    let registers: Vec<_> = expected
        .registers
        .iter()
        .map(|&(slot, _)| (slot, machine.state[slot.index()]))
        .collect();
    let words: Vec<_> = expected
        .words
        .iter()
        .map(|&(addr, _)| {
            (
                addr,
                machine
                    .address_space
                    .read(addr, Width::W32, Align::Any)
                    .ok(),
            )
        })
        .collect();
    let expected_words: Vec<_> = expected
        .words
        .iter()
        .map(|&(addr, word)| (addr, Some(word)))
        .collect();
    let pc = machine.state[TestIsa::PC.index()];
    first_difference("run", &expected_runs, &runs)
        .and_then(|()| first_difference("pc", &[expected.pc], &[pc]))
        .and_then(|()| first_difference("register", &expected.registers, &registers))
        .and_then(|()| first_difference("memory word", &expected_words, &words))
        .map_err(|m| Mismatch(format!("{}, expected: {m}", case.name)))
}

/// Runs `case` split at `deadlines` and compares its last run's end and cycle, its state, and its memory with the
/// run of `case` in one piece.
///
/// # Errors
/// The first [`Mismatch`]: the case's name, the slicing, and the first divergence.
pub fn check_slicing(case: &Case, deadlines: &[CycleAt]) -> Result<(), Mismatch> {
    let mut whole = start(case)?;
    let mut sliced = whole.clone();
    let whole_runs = drive(&mut whole, &[case.deadline]);
    let sliced_runs = drive(&mut sliced, deadlines);
    first_difference("last run", &[whole_runs.last()], &[sliced_runs.last()])
        .and_then(|()| first_difference("state word", &whole.state, &sliced.state))
        .and_then(|()| memory_difference(&whole.address_space, &sliced.address_space))
        .map_err(|m| Mismatch(format!("{} ({} slices): {m}", case.name, deadlines.len())))
}

/// Checks `case` against `expected` in one run, then the run split at every cycle against the run in one piece.
///
/// # Errors
/// The first [`Mismatch`].
pub fn check_case(case: &Case, expected: &Expected) -> Result<(), Mismatch> {
    check_expected(case, expected).and_then(|()| check_slicing(case, &every_cycle(case)))
}

/// The deadlines 1, 2, ... up to the case's deadline: a run split at every cycle.
#[must_use]
pub fn every_cycle(case: &Case) -> Vec<CycleAt> {
    (1..=case.deadline.get()).map(CycleAt::new).collect()
}
