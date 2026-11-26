//! The executor conformance suite.
//!
//! Hand-written IR units on a test ISA give the state, memory, run ends, and cycles of the reference step function,
//! for any slicing of the run, and the outcome each case expects.
//!
//! An executor crate enables the cargo feature `conformance` as a dev-dependency and runs [`check_case`] on every
//! case of [`cases`]; its property generators build their own [`Case`]s and run [`check`] with their slicings. The
//! expected outcomes anchor the reference: `sim`'s own tests run it through [`check_expected`].
//!
//! For instruction descriptions (`sim::desc`), [`evaluate`] is the reference evaluator of the description IR, and
//! [`described`] holds the suite's cases on a described test ISA.

mod cases;
pub mod described;
mod evaluate;
mod isa;
mod reference;

pub use cases::cases;
pub use evaluate::{Inputs, Stop, evaluate, evaluate_nodes};
pub use isa::{Step, TestInstruction, TestIsa, TestKey, TestSlot};
pub use reference::Reference;

use crate::budget::CycleBudget;
use crate::exec::{Core, Executor, RunEnd};
use crate::memory::{Access, AddressSpace, AddressSpaceBuilder, Align, RegionError, Width};
use crate::state::CoreState;
use crate::time::CycleAt;

/// The base of the read-only region that holds a case's instruction words.
pub const CODE_BASE: u32 = 0x0000_0000;
/// The base of the read-write region that holds a case's data: the last 64 KiB of the address space.
pub const DATA_BASE: u32 = 0xFFFF_0000;

/// A program of the test ISA and how long it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    /// What the case checks.
    pub name: String,
    /// The instruction table.
    pub isa: TestIsa,
    /// The instruction words from [`CODE_BASE`] on.
    pub code: Vec<u32>,
    /// The initial data from [`DATA_BASE`] on.
    pub data: Vec<u8>,
    /// The initial state words other than 0; the pc starts at [`CODE_BASE`].
    pub registers: Vec<(TestSlot, u32)>,
    /// The end of the run.
    pub deadline: CycleAt,
}

impl Case {
    /// The core at the start of the case, with the budget of a run to its deadline.
    ///
    /// # Errors
    /// The [`RegionError`] of code or data that doesn't fit the address space.
    pub fn core(&self) -> Result<Core<TestIsa>, RegionError> {
        let code = self.code.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut builder = AddressSpaceBuilder::new();
        builder
            .region(CODE_BASE, Access::ReadOnly, code)
            .and_then(|b| b.region(DATA_BASE, Access::ReadWrite, self.data.clone()))?;
        let address_space = builder.build();
        let mut state = CoreState::new();
        for &(slot, value) in &self.registers {
            state[slot] = value;
        }
        state.set_pc(CODE_BASE);
        Ok(Core {
            isa: self.isa.clone(),
            state,
            address_space,
            budget: CycleBudget::new(self.deadline),
        })
    }
}

/// What a case gives in one run to its deadline, worked out by hand from the IR's definitions, not by running code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    /// Each run's end and the cycle it ends at; a run that ends with a sync is run again.
    pub runs: Vec<(RunEnd, u64)>,
    /// The pc at the end.
    pub pc: u32,
    /// State words at the end; the others aren't checked.
    pub registers: Vec<(TestSlot, u32)>,
    /// Memory words at the end, by address; the others aren't checked.
    pub words: Vec<(u32, u32)>,
}

/// The first divergence of an executor from the reference or from a case's expected outcome.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct Mismatch(pub String);

/// Runs `case` on a fresh executor of `new_executor` against its expected outcome, then against the reference, once
/// to its deadline and once split at every cycle.
///
/// # Errors
/// The first [`Mismatch`], named after the case and the slicing.
pub fn check_case<E: Executor<TestIsa>>(
    case: &Case,
    expected: &Expected,
    mut new_executor: impl FnMut() -> E,
) -> Result<(), Mismatch> {
    check_expected(case, expected, new_executor())
        .and_then(|()| check(case, new_executor(), &[case.deadline]))
        .and_then(|()| check(case, new_executor(), &every_cycle(case)))
}

/// Runs `case` on `executor` in one run to its deadline and compares the outcome with `expected`.
///
/// # Errors
/// The first [`Mismatch`]: the case's name and the first divergence from `expected`.
pub fn check_expected<E: Executor<TestIsa>>(
    case: &Case,
    expected: &Expected,
    mut executor: E,
) -> Result<(), Mismatch> {
    let mut core = start(case)?;
    let runs = drive(
        &mut executor,
        &mut core,
        &[case.deadline],
        expected.runs.len() + 1,
    );
    let expected_runs: Vec<_> = expected
        .runs
        .iter()
        .map(|&(end, cycle)| (end, CycleAt::new(cycle)))
        .collect();
    let registers: Vec<_> = expected
        .registers
        .iter()
        .map(|&(slot, _)| (slot, core.state[slot]))
        .collect();
    let words: Vec<_> = expected
        .words
        .iter()
        .map(|&(addr, _)| {
            (
                addr,
                core.address_space.read(addr, Width::W32, Align::Any).ok(),
            )
        })
        .collect();
    let expected_words: Vec<_> = expected
        .words
        .iter()
        .map(|&(addr, word)| (addr, Some(word)))
        .collect();
    first_difference("run", &expected_runs, &runs)
        .and_then(|()| first_difference("pc", &[expected.pc], &[core.state.pc()]))
        .and_then(|()| first_difference("register", &expected.registers, &registers))
        .and_then(|()| first_difference("memory word", &expected_words, &words))
        .map_err(|m| Mismatch(format!("{}, expected: {m}", case.name)))
}

/// The core of `case` at its start.
fn start(case: &Case) -> Result<Core<TestIsa>, Mismatch> {
    case.core()
        .map_err(|e| Mismatch(format!("{}: {e}", case.name)))
}

/// The pc, then every state word.
fn state(core: &Core<TestIsa>) -> Vec<u32> {
    core::iter::once(core.state.pc())
        .chain(core.state.words().iter().copied())
        .collect()
}

/// The deadlines 1, 2, ... up to the case's deadline: a run split at every cycle.
#[must_use]
pub fn every_cycle(case: &Case) -> Vec<CycleAt> {
    (1..=case.deadline.get()).map(CycleAt::new).collect()
}

/// Runs `case` on the reference and on `executor` with the run split at `deadlines`, and compares each run's end and
/// cycle, then the final state and memory.
///
/// A run that ends with a sync is run again to the same deadline; a fault ends the case.
///
/// # Errors
/// The first [`Mismatch`]: the case's name, the slicing, and the first divergence.
pub fn check<E: Executor<TestIsa>>(
    case: &Case,
    mut executor: E,
    deadlines: &[CycleAt],
) -> Result<(), Mismatch> {
    let start = start(case)?;
    let (mut expected, mut actual) = (start.clone(), start);
    let expected_runs = drive(&mut Reference, &mut expected, deadlines, usize::MAX);
    let actual_runs = drive(
        &mut executor,
        &mut actual,
        deadlines,
        expected_runs.len() + 1,
    );
    first_difference("run", &expected_runs, &actual_runs)
        .and_then(|()| {
            first_difference("state word (0: the pc)", &state(&expected), &state(&actual))
        })
        .and_then(|()| memory_difference(&expected.address_space, &actual.address_space))
        .map_err(|m| Mismatch(format!("{} ({} slices): {m}", case.name, deadlines.len())))
}

/// Each run's end and the cycle it ended at, at most `limit` runs: an executor that runs more than the reference
/// differs already, and may never stop.
fn drive<E: Executor<TestIsa>>(
    executor: &mut E,
    core: &mut Core<TestIsa>,
    deadlines: &[CycleAt],
    limit: usize,
) -> Vec<(RunEnd, CycleAt)> {
    let mut runs = Vec::new();
    let mut slices = deadlines.iter();
    let mut slice = slices.next();
    while let Some(&deadline) = slice
        && runs.len() < limit
    {
        core.budget.set_deadline(deadline);
        let end = executor.run(core);
        runs.push((end, core.budget.now()));
        match end {
            RunEnd::Sync => {}
            RunEnd::BudgetSpent => slice = slices.next(),
            RunEnd::Fault { .. } => break,
        }
    }
    runs
}

fn first_difference<T: PartialEq + core::fmt::Debug>(
    what: &str,
    expected: &[T],
    actual: &[T],
) -> Result<(), Mismatch> {
    let at = (0..expected.len().max(actual.len())).find(|&i| expected.get(i) != actual.get(i));
    at.map_or(Ok(()), |i| {
        Err(Mismatch(format!(
            "{what} {i}: reference {:x?}, executor {:x?}",
            expected.get(i),
            actual.get(i)
        )))
    })
}

fn memory_difference(expected: &AddressSpace, actual: &AddressSpace) -> Result<(), Mismatch> {
    expected
        .regions
        .iter()
        .zip(&actual.regions)
        .try_for_each(|(e, a)| {
            first_difference(
                &format!("byte of the region at {:#010x}", e.base),
                &e.bytes,
                &a.bytes,
            )
        })
}
