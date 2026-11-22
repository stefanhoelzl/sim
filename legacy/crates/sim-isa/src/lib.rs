//! The instruction-set seam between a core and the machine (specs/architecture/core-machine.md,
//! "`InstructionSet` in crate `sim-isa`"): an [`InstructionSet`] decodes guest code into IR blocks
//! ([`Translation`]) for a configuration and an entry state, names the typed traps and helpers behind the IR's neutral ids,
//! and puts the cycles of every instruction into the IR (the instruction set is built for a core's timing). The core executes what the ISA decodes;
//! the machine passes the typed values through and holds no architecture knowledge.
#![forbid(unsafe_code)]

use std::hash::Hash;

use sim_ir::{HelperId, TrapId, VerifyError};

pub use sim_ir::{BlockStart, Translation};

/// Why a block could not be translated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TranslateError {
    /// The halfword at `addr` of the first instruction could not be fetched (a later fetch failure ends the
    /// block before that instruction).
    Fetch {
        /// Address of the halfword.
        addr: u32,
    },
    /// The front-end's block breaks an IR rule (a front-end bug): the first violation its `sim_ir::Builder`
    /// recorded.
    Invalid(VerifyError),
}

/// An instruction set as the machine uses it.
///
/// Built by the core with the instruction timing of its
/// implementation (`Thumb::new(&costs::CORTEX_M33)`); the blocks it translates carry the cycles of every
/// instruction (`InstrStart`).
pub trait InstructionSet {
    /// Synchronous events of translated code (reported with the IR's `TrapId`s).
    type Trap: Copy;
    /// Calls from translated code into the core (the IR's `HelperId`s).
    type Helper: Copy;
    /// Rarely changing state translation depends on (Thumb: the `CCR` trap enables and `EPSR.T`): the JIT
    /// flushes its code cache when it changes (core-machine.md "Translation inputs").
    type Config: Copy + Eq;
    /// State at block entry beyond the PC that translation depends on (Thumb: ITSTATE): part of the block
    /// key. `Entry::default()` is the common state (outside an IT block), cached in the fastest tables.
    type Entry: Copy + Eq + Hash + Default;

    /// Translates at most `max` (at least 1) instructions from `start.pc`, entered in state `start.entry`,
    /// under `cfg`; `fetch` reads the halfword at an address (`None`: not fetchable).
    ///
    /// # Errors
    /// [`TranslateError::Fetch`] if the first instruction cannot be fetched.
    fn translate(
        &self,
        fetch: &mut dyn FnMut(u32) -> Option<u16>,
        start: BlockStart<Self::Entry>,
        cfg: Self::Config,
        max: u32,
    ) -> Result<Translation, TranslateError>;

    /// The trap behind `id` (an id from a block this instruction set translated).
    fn trap(&self, id: TrapId) -> Self::Trap;

    /// The helper behind `id` (an id from a block this instruction set translated).
    fn helper(&self, id: HelperId) -> Self::Helper;

    /// Whether a call of the helper behind `id` with `args` may make work due (an exception, a wakeup, a debug
    /// event): then the block ends after it; helpers that cannot (pure ones like Arm `MRS`, and `CPSID`, which
    /// only masks) let it go on (core-machine.md "The core boundary", "Block end"). Marked per `id` in a const table of
    /// the instruction set; an entry may depend on an argument that is an immediate of the instruction.
    fn helper_may_make_work_due(&self, id: HelperId, args: &[u64]) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translate_errors_differ() {
        assert_ne!(
            TranslateError::Fetch { addr: 2 },
            TranslateError::Invalid(VerifyError::NoEntryInstrStart)
        );
    }
}
