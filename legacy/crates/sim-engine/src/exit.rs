//! How a run ends, and the exit word generated code returns to the dispatcher.
#![forbid(unsafe_code)]

use sim_ir::{RegId, TrapId, WaitKind};

use crate::runtime::CodeError;

/// Why [`Engine::run`](crate::Engine::run) returned (the JIT side of `CoreEvent`, specs/architecture/core-machine.md).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit<F> {
    /// The cycle budget is used up (the run ended at the first instruction boundary at or after it); `pc`
    /// is the next instruction.
    Budget,
    /// A slow-path call requested an exit; `pc` is the next instruction.
    ExitRequested,
    /// A `Trap` terminator; `pc` is the trapping instruction.
    Trap(TrapId),
    /// A `Wait` terminator; `pc` is the waiting instruction.
    Wait(WaitKind),
    /// An indirect branch to an exit target ([`Engine::with_exit_targets`]); `pc` is the target.
    ///
    /// [`Engine::with_exit_targets`]: crate::Engine::with_exit_targets
    IndirectBranch,
    /// Execution reached the breakpoint at `pc`, its instruction not executed (every instruction is checked,
    /// the one a run resumes at from Debug state excepted: [`Engine::set_breakpoint`](crate::Engine::set_breakpoint)).
    Breakpoint,
    /// [`Engine::step`](crate::Engine::step) executed its instruction; `pc` is the next one.
    Stepped,
    /// A guest fault; `pc` is the faulting instruction (or the fetch address).
    Fault(F),
}

/// Result of a run: the exit, where to continue, and the cycles consumed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult<F> {
    /// Why the run ended.
    pub exit: Exit<F>,
    /// Guest PC (meaning per [`Exit`] variant).
    pub pc: u32,
    /// Cycles consumed: block costs of the executed instructions (the cycles of their `InstrStart`s).
    pub cycles: u64,
    /// The cycles of the instruction the run stopped at, included in `cycles`, for the exits at an instruction
    /// that may not complete: [`Exit::Trap`], [`Exit::Fault`] and [`Exit::IndirectBranch`] (0 for the others).
    /// A fault or a trap that returns to the instruction does not retire it, and a branch to an exit target
    /// pends an exception return, which leaves the program counter to the exception logic (Arm `TopLevel`: the
    /// instruction advances only if it completed and no exception return is pending).
    pub stop_cycles: u64,
}

/// A host-side error: the register type does not fit the layout, the front-end produced something the JIT cannot
/// compile, or a JIT bug was caught.
#[derive(Debug, thiserror::Error)]
pub enum JitError {
    /// A register missing from the state layout.
    #[error("register {0:?} is not in the state layout")]
    UnknownRegister(RegId),
    /// A register slot narrower than the register's IR type.
    #[error("register {0:?} is accessed wider than its slot")]
    NarrowSlot(RegId),
    /// Value indices of 65535 or more (the interpreter's value slots are 16 bits wide).
    #[error("block at {pc:#010x} has value indices of 65535 or more")]
    TooManyValues {
        /// Block entry.
        pc: u32,
    },
    /// More helper arguments than the slow-path encoding carries (255).
    #[error("helper call with more than 255 arguments")]
    TooManyHelperArgs,
    /// Cranelift rejected the lowered function.
    #[error(transparent)]
    Codegen(#[from] CodeError),
    /// A block whose instructions cost no cycles (a loop of it would never use up a budget).
    #[error("block at {pc:#010x} costs no cycles")]
    ZeroCost {
        /// Block entry.
        pc: u32,
    },
    /// An instruction costs more cycles than an exit word can carry.
    #[error("instruction at {pc:#010x} costs {cycles} cycles")]
    InstrCost {
        /// The instruction.
        pc: u32,
        /// Its cost.
        cycles: u32,
    },
    /// A compile worker of background compilation died (a panic); reported at every dispatch after it.
    #[error("the compile worker failed: {0}")]
    CompileWorker(String),
    /// Broken invariant (a JIT bug): generated code returned an exit word with a reason the lowering never
    /// emits.
    #[error("JIT bug: exit word with unknown reason {reason} at {pc:#010x}")]
    UnknownExit {
        /// The reason byte of the exit word.
        reason: u8,
        /// The PC field of the exit word.
        pc: u32,
    },
    /// Broken invariant (a JIT bug): generated code returned a `Resume` word of a block, or of an exit of it,
    /// that keeps no program for it.
    #[error("JIT bug: Resume exit {exit} of block {block} keeps no program")]
    UnknownResume {
        /// The block's identity (its cache index, the PC field of the word).
        block: u32,
        /// The exit's index (the payload of the word).
        exit: u64,
    },
}

/// Exit word: `pc | reason << 32 | payload << 40`. For `Budget`, `ConstFault` and `Resume` the pc field holds the
/// identity (cache index) of the block that returned: the dispatcher finds the PC (block entry, faulting
/// instruction) in the block's side data.
pub(crate) mod word {
    /// Why generated code returned (the reason byte of the exit word).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    #[repr(u8)]
    pub(crate) enum Reason {
        Jump = 0,
        Indirect = 1,
        Trap = 2,
        Wait = 3,
        Budget = 4,
        Stop = 5,
        Fault = 6,
        ConstFault = 7,
    }

    /// Code of the word of a `Resume` exit (tail-less Stop, `lower/stop.rs`): a slow path asked to stop and the
    /// rest of its instruction has an effect. The dispatcher runs that rest in the block's interpreter program
    /// (`interp::resume`) and decodes the exit word of that. Not a [`Reason`]: the decoder meets it in the
    /// branch of codes outside [`Reason::ALL`], so the dispatch loop pays nothing for it (callgrind,
    /// `dispatch/unchained_flash`: +4 Ir per dispatch for a test of its own).
    pub(crate) const RESUME: u8 = 8;

    /// `Ok` for the [`RESUME`] code, else `unknown` (the error of a code that is no reason): the decoder's cold
    /// branch states the choice as a value, so the generic decoder holds no arm of its own for a JIT bug.
    pub(crate) fn only_resume(code: u8, unknown: super::JitError) -> Result<(), super::JitError> {
        if code == RESUME { Ok(()) } else { Err(unknown) }
    }

    impl Reason {
        /// Every reason, indexed by its code.
        pub(crate) const ALL: [Self; 8] = [
            Self::Jump,
            Self::Indirect,
            Self::Trap,
            Self::Wait,
            Self::Budget,
            Self::Stop,
            Self::Fault,
            Self::ConstFault,
        ];

        /// The reason with code `code` of an exit word at `pc`.
        ///
        /// # Errors
        /// [`JitError::UnknownExit`] for codes the lowering never emits (a broken invariant) and for [`RESUME`],
        /// which the decoder resolves before it asks.
        ///
        /// [`JitError::UnknownExit`]: super::JitError::UnknownExit
        pub(crate) fn of(code: u8, pc: u32) -> Result<Self, super::JitError> {
            match Self::ALL.get(usize::from(code)) {
                Some(&reason) => Ok(reason),
                None => Err(super::JitError::UnknownExit { reason: code, pc }),
            }
        }
    }

    pub(crate) const fn pack(reason: Reason, pc: u32, payload: u64) -> u64 {
        pc as u64 | (reason as u64) << 32 | payload << 40
    }

    /// The most cycles an instruction may cost: the stop cost of an exit word is the low byte of its payload
    /// (the plan rejects blocks with a dearer instruction, [`JitError::InstrCost`](super::JitError::InstrCost)).
    pub(crate) const MAX_STOP_COST: u32 = 0xFF;

    /// The word of an exit that stops at an instruction costing `cost` cycles (at most [`MAX_STOP_COST`]):
    /// `payload` above the stop cost. The run reports the cost ([`RunResult::stop_cycles`](super::RunResult)).
    pub(crate) const fn pack_stop(reason: Reason, pc: u32, payload: u64, cost: u64) -> u64 {
        pack(reason, pc, payload << 8 | cost)
    }

    /// `(payload, stop cost)` of the payload of a word made by [`pack_stop`].
    pub(crate) const fn split_stop(payload: u64) -> (u64, u64) {
        (payload >> 8, payload & 0xFF)
    }

    /// The word of `Resume` exit `exit` of block `block` (its identity).
    pub(crate) const fn pack_resume(block: u32, exit: u64) -> u64 {
        block as u64 | (RESUME as u64) << 32 | exit << 40
    }

    /// `(reason code, pc, payload)`.
    #[expect(clippy::cast_possible_truncation, reason = "field extraction")]
    pub(crate) const fn unpack(w: u64) -> (u8, u32, u64) {
        ((w >> 32) as u8, w as u32, w >> 40)
    }
}
