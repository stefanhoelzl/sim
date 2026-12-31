//! The translator's side of an architecture: [`Translate`] writes a block's x86-64 code into a [`BlockOut`], which
//! holds the assembler, writes the block's exits and its accesses, and knows the context's layout
//! (specs/architecture/translator.md, "How it works"). One `BlockOut` writes every block of a layout: its buffers are
//! reserved once and kept, so writing a block allocates nothing (translator.md, "Compiling allocates nothing").
//!
//! ```text
//!  engine ──► BlockOut::new(layout) ──► clear ──► Translate::translate(code, key, out) ──► BlockOut::finish
//!                                         ▲         │ begin(), asm(), exit_*(), read/write()│ the code's bytes
//!                                         │         ▼                                       ▼
//!                                         └──── the next block ◄──────────────── the engine places them
//! ```
//!
//! The ABI of the code: [`BlockOut::CONTEXT`], the stack pointer, is the engine's context less the stack's depth,
//! which [`BlockOut`] alone knows and changes ([`BlockOut::stage`], a slow call's pushes); [`BlockOut::STATE`] holds the
//! core's state and [`BlockOut::BUDGET`] the budget; rax, rcx, and rdx are scratch; the architecture keeps guest state
//! in the host registers of [`Translate::save_map`] across blocks. Every exit leaves at depth 0, the stack pointer the
//! context's base, and the state exact but for the registers of the map, which the engine's exit stub stores
//! (translator.md, "The code's registers").
//!
//! The budget (translator.md, "The budget"): a block takes its max, the cycles of its most expensive exit, off the
//! budget at its start and goes on if what is left isn't negative; each exit gives back what it costs less. Where the
//! max doesn't fit, the block gives it back and leaves with [`ExitReason::Partial`], and the engine goes on in the
//! block's stepping version (specs/architecture/exceptions.md, "The stepping version"), which checks the deadline at
//! each [`Boundary`] and leaves with [`ExitReason::Step`] at the first one the deadline reaches; the engine patches the
//! partial exit's NOP, where the block's check leads, to the version, so that a stop there writes no code again.

use core::ops::Range;

use dynasmrt::x64::X64Relocation;
use dynasmrt::{DynamicLabel, DynasmApi, DynasmError, DynasmLabelApi, VecAssembler, dynasm};

use self::__private::{Assemble, AssembleFlags};
use super::enc::{self, Alu, Size};
use super::{Align, Alignment, Execution, Fault, Moved};
use crate::memory::{MapAccess, Transfer, Width};
use crate::time::CycleCount;

/// The patch site of an unchained or a partial exit: the 5-byte NOP `nop dword [rax + rax*1 + 0]` (Intel SDM 325462-093,
/// vol. 2B, NOP, "Recommended Multi-Byte Sequence of NOP Instruction").
const NOP5: [u8; 5] = [0x0F, 0x1F, 0x44, 0x00, 0x00];

/// The assembler a block is written with.
pub type Assembler = VecAssembler<X64Relocation>;

/// Where a block starts: the pc and the architecture's key word, whatever else its code depends on (Armv8-M: ITSTATE
/// and EPSR.T).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockKey {
    /// The address of the block's first instruction.
    pub pc: u32,
    /// The architecture's key word.
    pub word: u32,
}

/// An x86-64 general-purpose register, by its encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HostReg {
    /// rax.
    Rax,
    /// rcx.
    Rcx,
    /// rdx.
    Rdx,
    /// rbx.
    Rbx,
    /// rsp.
    Rsp,
    /// rbp.
    Rbp,
    /// rsi.
    Rsi,
    /// rdi.
    Rdi,
    /// r8.
    R8,
    /// r9.
    R9,
    /// r10.
    R10,
    /// r11.
    R11,
    /// r12.
    R12,
    /// r13.
    R13,
    /// r14.
    R14,
    /// r15.
    R15,
}

impl HostReg {
    /// The register's number in an instruction's encoding, what `dynasm!`'s dynamic registers take.
    #[must_use]
    pub const fn id(self) -> u8 {
        self as u8
    }

    /// Whether a System V call keeps the register: rbx, rbp, rsp, r12 to r15.
    #[must_use]
    pub const fn callee_saved(self) -> bool {
        matches!(
            self,
            Self::Rbx | Self::Rsp | Self::Rbp | Self::R12 | Self::R13 | Self::R14 | Self::R15
        )
    }
}

/// A host register an architecture may keep guest state in across blocks.
///
/// Any but the scratch registers (rax, rcx, rdx), the stack pointer, which is [`BlockOut::CONTEXT`],
/// [`BlockOut::STATE`], and [`BlockOut::BUDGET`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MapReg(HostReg);

impl MapReg {
    /// rbx.
    pub const RBX: Self = Self(HostReg::Rbx);
    /// rbp.
    pub const RBP: Self = Self(HostReg::Rbp);
    /// rsi.
    pub const RSI: Self = Self(HostReg::Rsi);
    /// rdi.
    pub const RDI: Self = Self(HostReg::Rdi);
    /// r8.
    pub const R8: Self = Self(HostReg::R8);
    /// r9.
    pub const R9: Self = Self(HostReg::R9);
    /// r10.
    pub const R10: Self = Self(HostReg::R10);
    /// r11.
    pub const R11: Self = Self(HostReg::R11);
    /// r12.
    pub const R12: Self = Self(HostReg::R12);
    /// r13.
    pub const R13: Self = Self(HostReg::R13);

    /// `reg` as a register of the map, if it may be one.
    #[must_use]
    pub const fn new(reg: HostReg) -> Option<Self> {
        match reg {
            HostReg::Rax
            | HostReg::Rcx
            | HostReg::Rdx
            | HostReg::Rsp
            | HostReg::R14
            | HostReg::R15 => None,
            reg => Some(Self(reg)),
        }
    }

    /// The host register.
    #[must_use]
    pub const fn host(self) -> HostReg {
        self.0
    }
}

/// An argument of a call ([`BlockOut::call_value`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arg {
    /// The `u32` of the state at the displacement that [`BlockOut::field`] gives.
    Field(i32),
    /// A constant.
    Imm(u32),
}

/// What a translator reads code through: the core's fetch.
///
/// It reads the content at an address from the bus the core runs on and widens its target's translated range over
/// the bytes it read, so that a write of the core that a target accepts into that range discards the code translated
/// from that bus. The engine implements it; an architecture reaches code only through it. A call through `dyn` happens
/// at a translated halfword, never at an access.
pub trait Fetch {
    /// The value of `width` at `addr`, zero-extended, in the bus's byte lanes, its bytes in its target's translated
    /// range.
    ///
    /// # Errors
    /// [`FaultKind::Bus`](super::FaultKind::Bus) of a [`AccessKind::Fetch`](super::AccessKind::Fetch) at `addr` where
    /// the bus has no content there.
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault>;
}

/// An architecture the translator runs: it writes the code of a block into a [`BlockOut`].
///
/// # Safety
/// The engine runs the code an implementation writes as it is. The code keeps the ABI of [`BlockOut`]: it leaves
/// [`BlockOut::STATE`] and the callee-saved registers outside [`Translate::save_map`] and [`BlockOut::BUDGET`] as it
/// found them, changes the budget only through [`BlockOut`]'s code, and moves the stack pointer only through
/// [`BlockOut::stage`] and [`BlockOut::unstage`], so that it is the context's base less the depth [`BlockOut`] knows at
/// every exit, call, and access; it reads and writes the stage's words only while the stage is open; it jumps to a
/// [`ColdLabel`] only from the depth where the label was made, and binds it only through [`BlockOut::bind_cold`], once;
/// it reads and writes memory only within `size_of::<State>()` of [`BlockOut::STATE`], and guest memory only through
/// [`BlockOut::read`] and [`BlockOut::write`]; it calls Rust only through those accesses and
/// [`BlockOut::call_state`], whose function is one of the architecture's own [`Translate::State`] and reads and writes
/// only the state: before the call the code stores into the state what the function reads of the registers of the map,
/// and after it loads what the function wrote of them, and [`BlockOut::call_value`], whose function reads and writes
/// neither the state nor guest memory; it uses the host CPU's features SSE4.1 and BMI2, and FMA and F16C only where
/// [`Layout::fp`] is [`FpForm::Fma`]; it finds MXCSR's control bits at the default, 0x1F80, round to nearest, no flush to
/// zero, and every exception masked, and changes none of them, while the sticky flags may hold anything; and it leaves
/// the block only through the exits of [`BlockOut`].
/// Every label it jumps to is defined in the block. [`Translate::translate_stepping`] keeps the same rules. The engine
/// enters a block at its start, and a stepping version at the code of one of its [`Boundary`]s, with the rest of the
/// version's charge taken off the budget: there the stack pointer is the context's base, no stage open, the scratch registers, the
/// xmm registers, and the host flags hold no value, and the state is whole, every flag and ITSTATE in the state. The
/// engine also writes a jump to the version's first boundary over the partial exit's patch site, where a block's check
/// leads. A boundary may lie inside the 5 bytes an access patches at the end of an instruction whose access changed
/// translated code (`patched-exit`); the engine enters no boundary of that version after the patch, since the change
/// takes a fresh key of the code, whose flush forgets the version first. [`Translate::state_mut`] returns the same state
/// at every call, with no side effect, and only the engine calls it: for the run's state pointer, which it takes as
/// [`BlockOut::STATE`] at each entry. [`Translate::translate_copy`] keeps the same rules: the copy's exits are
/// [`BlockOut::exit_ended`], its accesses' ends lead to its own entries ([`EndTo::Label`]), and it writes an entry
/// ([`BlockOut::entry`]) after each access, in the order of the block's accesses of the instruction. The engine enters a
/// copy, at [`ExitReason::Resume`], at the entry after the access that ended the run or asked for the engine, with the
/// stage open at that access's depth and its words in the code stack as the block left them (`stage-stays`), the
/// access's value in eax, every flag and ITSTATE in the state, and the budget as the block left it; the entry puts eax
/// back, and the code after it is the instruction's code after that access. [`Translate::read_own`] and
/// [`Translate::write_own`] run inside an access of the code, where the state's pc is stale and the registers of the
/// map lie outside the state: they read and write only the words that the code keeps in the state across an access.
#[expect(
    unsafe_code,
    reason = "the engine runs the code an architecture writes: the trait states what that code upholds (coding-guidelines.md, \"unsafe\")"
)]
pub unsafe trait Translate {
    /// The core's state, which the architecture's value holds and the code reads and writes in place.
    type State: Copy + core::fmt::Debug;

    /// Why a core stops: what [`Translate::execution`] answers for a core that runs no instruction until it is
    /// resumed.
    type Stop: Copy + core::fmt::Debug;

    /// The state the architecture's value holds: the engine's, for its address, whose layout the architecture gives
    /// ([`Translate::load_map`]).
    ///
    /// # Safety
    /// Only the engine calls it, for the run's state pointer. An implementation returns the same state at every call,
    /// with no side effect.
    #[expect(
        unsafe_code,
        reason = "the engine takes the state's address for the code it runs (coding-guidelines.md, \"unsafe\")"
    )]
    unsafe fn state_mut(&mut self) -> &mut Self::State;

    /// What the core does by its state, at a run's start, after each exit that changed the state, and where a core's loop
    /// asks whether it sleeps. Before it answers, the architecture may write into its state what the core takes next.
    /// Asked again with nothing in between, it answers the same and changes nothing.
    fn execution(&mut self) -> Execution<Self::Stop>;

    /// Writes the exception of `fault` into the state: an access's, or a fetch's while translating, at the state's pc;
    /// the run goes on at the state's key, where the architecture's code takes it.
    fn fault(&mut self, fault: Fault);

    /// Leaves the stop the core is in, the debugger's: the core runs on from `return_address`.
    fn resume(&mut self, return_address: u32);

    /// Sets the pc of the state: the engine's, after each exit.
    fn set_pc(&mut self, pc: u32);

    /// The core's alignment of a data access of `width` at `addr` that an instruction asks `align` of: the one transfer
    /// the core makes it, the transfers it splits it into and the core's fault at which it stops, if any, or the core's
    /// refusal. The engine's access calls it.
    fn align(addr: u32, width: Width, align: Align) -> Alignment;

    /// The addresses of the registers the core answers itself, empty for an architecture with none.
    ///
    /// A load or store of the core there reaches no target: a chip with a window over one of them has no translator for
    /// the architecture. Each access arrives aligned: [`Translate::align`] refuses an unaligned one there, or stops it
    /// before its first transfer there.
    const OWN: Range<u32>;

    /// The value of the core's load at `transfer`, inside [`Translate::OWN`], zero-extended; `None` is a bus fault at
    /// its address, and the state is as before. `at` is the run's cycle at which the load's instruction starts, before
    /// that of [`Translate::event`].
    fn read_own(state: &mut Self::State, transfer: Transfer, at: CycleCount) -> Option<u32>;

    /// The core's store of `value`, whose low bits the transfer's width takes, at `transfer`, inside
    /// [`Translate::OWN`]; `at` as [`Translate::read_own`]'s.
    ///
    /// `None` is a bus fault, and the state is as before; `Some(true)` where the store changed what the core takes
    /// next, or moved [`Translate::event`]: the engine asks both at the boundary after the instruction. A store that no
    /// instruction makes, of an exception's frame, never answers it, since its access has no copy
    /// ([`Translate::translate_copy`]).
    fn write_own(
        state: &mut Self::State,
        transfer: Transfer,
        value: u32,
        at: CycleCount,
    ) -> Option<bool>;

    /// The run that just ended used `cycles` of the core's clock: at the end of every run, before the next one's cycles
    /// count from 0.
    fn spent(&mut self, cycles: CycleCount);

    /// The run's cycle of the core's own next event, such as a timer's of the core, counted from the run's start and at
    /// least one after it; `None` where it has none. No instruction of the run starts at or after it: the run ends at
    /// the first boundary there, and [`Translate::spent`] sees it.
    fn event(&self) -> Option<CycleCount>;

    /// Input `n` of the core, such as an interrupt line, moved since the core last ran, as `moved` says: called between
    /// runs, the state whole, once per input that moved. What it makes due the core takes where the engine asks
    /// [`Translate::execution`] next.
    fn input(&mut self, n: u32, moved: Moved);

    /// Writes the code of the block that starts at `entry` into `out`, its instructions read by `code`'s [`Fetch::fetch`],
    /// the core's, which widens its target's translated range over them.
    ///
    /// # Errors
    /// The [`Fault`] of the fetch of the block's first instruction.
    fn translate(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault>;

    /// Writes the stepping version of the block that starts at `entry` into `out`: the same instructions, which charge
    /// as the block does, with no check of the budget at its start ([`BlockOut::begin_stepping`]); at each instruction
    /// boundary, the first one's too, the whole state, every flag in the state, and the check of the deadline
    /// ([`BlockOut::step`]), whose [`Boundary`]'s word is the key's there.
    ///
    /// # Errors
    /// As [`Translate::translate`].
    fn translate_stepping(
        &self,
        code: &mut dyn Fetch,
        entry: BlockKey,
        out: &mut BlockOut,
    ) -> Result<(), Fault>;

    /// Writes into `out` the cold copy of the instruction at `at`, whose key's word is that of a block that starts
    /// there, inside a block, `within` its cycles before it and its max: the instruction again, its exits leaving for
    /// the engine at its end ([`BlockOut::exit_ended`]), and an entry after each of its accesses ([`BlockOut::entry`]),
    /// where the engine enters it after an access that ended the run or asked for the engine ([`ExitReason::Resume`]).
    /// Where one of its later accesses does either too, it goes on in the copy.
    ///
    /// # Errors
    /// As [`Translate::translate`].
    fn translate_copy(
        &self,
        code: &mut dyn Fetch,
        at: BlockKey,
        within: (u32, BlockCycles),
        out: &mut BlockOut,
    ) -> Result<(), Fault>;

    /// Completes the state where a run left after a store that changed translated code, from the `word` the
    /// architecture gave [`BlockOut::changed_exit`]. The engine sets the pc, and the registers of the map are in the
    /// state already.
    fn stopped(&mut self, word: u32);

    /// The key of the block that starts at the state: a run's start, an indirect miss.
    fn key(&self) -> BlockKey;

    /// The host registers that hold guest state across blocks: the engine's entry stub fills them from the state
    /// fields of [`Translate::load_map`], its exit stub stores them, and an access keeps them.
    fn save_map(&self) -> &'static [MapReg];

    /// The byte offset in the state of each register of [`Translate::save_map`], in its order.
    fn load_map(&self) -> &'static [usize];
}

/// Why a block's code returned to the engine, the word it leaves in the context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ExitReason {
    /// The deadline reached at a boundary of a stepping version ([`BlockOut::step`]), at the pc, the state whole: the
    /// run ends there, its budget spent.
    Step,
    /// A direct exit or a raise not yet chained: the engine finds the block of the state and writes the jump to it over
    /// the NOP.
    Unchained,
    /// An indirect exit whose pc the table doesn't hold: the engine finds the block of the state and fills the table.
    Miss,
    /// A branch the table can't take (Armv8-M: to EPSR.T 0): the engine goes on with the block of the state.
    Lookup,
    /// A memory access faulted, at the pc, the fault in the context: the engine gives it [`Translate::fault`].
    Fault,
    /// A block's max doesn't fit the budget: nothing of it ran, the address past the exit's patch site, a 5-byte NOP the
    /// check's jump leads to, in the context; the engine goes on in the block's stepping version and writes a jump to it
    /// over the NOP.
    Partial,
    /// A store changed translated code: the run left at the next instruction, the boundary's word in the context, from
    /// which [`Translate::stopped`] completes the state; the engine flushes its cache and goes on.
    CodeChanged,
    /// The code changed the core's state, at the pc where the core goes on: the engine asks [`Translate::execution`] what
    /// the core does there.
    State,
    /// An access ended the run, or [`Translate::write_own`] asked for the engine: the code left at the next
    /// instruction, the boundary's word in the context, from which [`Translate::stopped`] completes the state. The
    /// engine bounds the run by [`Translate::event`] and asks [`Translate::execution`] there, and ends the run only
    /// where the access did, by the bus's end flag ([`Bus::take_end`](crate::memory::Bus::take_end)), or where its time
    /// is up.
    Ended,
    /// An access ended the run or asked for the engine inside a block: the code left after it, the access's value, the
    /// stage, and where the
    /// instruction goes on in the context ([`Resume`]); the engine enters the instruction's cold copy there, which it
    /// compiles at its first use ([`Translate::translate_copy`]), and the copy leaves by [`ExitReason::Ended`].
    Resume,
}

/// A word that names no [`ExitReason`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} names no exit reason")]
pub struct InvalidExitReason(pub u32);

impl TryFrom<u32> for ExitReason {
    type Error = InvalidExitReason;

    fn try_from(word: u32) -> Result<Self, InvalidExitReason> {
        // #[gamma::skip(collection.reverse_array, reason = "the table is searched by value")]
        [
            Self::Step,
            Self::Unchained,
            Self::Miss,
            Self::Lookup,
            Self::Fault,
            Self::Partial,
            Self::CodeChanged,
            Self::State,
            Self::Ended,
            Self::Resume,
        ]
        .into_iter()
        .find(|&reason| reason as u32 == word)
        .ok_or(InvalidExitReason(word))
    }
}

/// How a raise exit ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Raise {
    /// The architecture wrote an exception into the state, which its block at the state's key takes: a jump, chained at
    /// its first use to the block of the state, which leaves the address in the context, as a direct exit does.
    Exception(u32),
    /// A branch to the address in the register that the indirect table can't take: the engine goes on with the
    /// block of the state there, which raises (Armv8-M: INVSTATE).
    Target(HostReg),
    /// The core's state changed, which the architecture wrote into it, and the core goes on at the address: the engine
    /// asks [`Translate::execution`] what the core does there (Armv8-M: after a change of a mask, or a BKPT's halt).
    State(u32),
    /// As [`Raise::State`], at the address in the register (Armv8-M: an exception's handler, whose entry a fault left).
    StateAt(HostReg),
}

/// Where an access leads that ended the run or asked for the engine ([`BlockOut::end_at`], [`Layout::ends_runs`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndTo {
    /// Out of the block, to the engine, which enters the cold copy of the access's instruction after the same access:
    /// the instruction's key `word` there, the access its `access`-th ([`ExitReason::Resume`]).
    Copy {
        /// The key's word of a block that starts at the instruction.
        word: u32,
        /// The access's number among the instruction's, from 0.
        access: u8,
    },
    /// To the label: the place after the same access in the cold copy being written.
    Label(DynamicLabel),
}

/// What a run leaves in the context where an access ended it inside a block ([`ExitReason::Resume`]).
///
/// The pc is the instruction's: the engine finds the instruction's cold copy by it and the site, and the copy's entry
/// puts the value back ([`BlockOut::entry`]); the stage stays in the code stack (`stage-stays`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resume {
    /// The access's value, a load's.
    pub value: u32,
    /// The site of the access ([`Resume::site_of`]): one word, which the block's path writes by one store.
    pub site: u64,
}

impl Resume {
    /// The site of the `access`-th access of the instruction whose key's word is `word`, inside a block of `max` with
    /// `cycles` before it: the word's 9 bits, the access's 8, and the 23 bits of each count.
    #[must_use]
    pub const fn site_of(word: u32, access: u8, cycles: BlockCycles, max: BlockCycles) -> u64 {
        (word & 0x1FF) as u64
            | (access as u64) << 9
            | (cycles.get() as u64) << 17
            | (max.get() as u64) << 40
    }

    /// The key's word of a block that starts at the instruction.
    #[must_use]
    pub const fn word(&self) -> u32 {
        (self.site & 0x1FF) as u32
    }

    /// The access's number among the instruction's, from 0.
    #[must_use]
    pub const fn access(&self) -> usize {
        (self.site >> 9 & 0xFF) as usize
    }

    /// The block's cycles before the instruction.
    #[must_use]
    pub const fn cycles(&self) -> u32 {
        (self.site >> 17 & 0x7F_FFFF) as u32
    }

    /// The block's max, to which the budget the copy goes on with is relative.
    #[must_use]
    pub const fn max(&self) -> u32 {
        (self.site >> 40 & 0x7F_FFFF) as u32
    }
}

/// The offsets of [`Resume`]'s fields.
const RESUME_VALUE: usize = core::mem::offset_of!(Resume, value);
const RESUME_SITE: usize = core::mem::offset_of!(Resume, site);

/// The offset of a field of [`Resume`], which is a hundred bytes.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "a field of Resume lies at fewer than a hundred bytes"
)]
const fn offset(field: usize) -> i32 {
    field as i32
}

/// Where the cold copy of an instruction whose access ended the run or asked for the engine leaves
/// ([`BlockOut::exit_ended`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EndAt {
    /// The address: the next instruction's, or a branch's target known at translation.
    Pc(u32),
    /// The address in the register: a branch's target known at run time, such as a loaded pc.
    Reg(HostReg),
}

/// Where a faulting access stops the run: the instruction's address and the block's cycles before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaultExit {
    /// The address of the instruction.
    pub pc: u32,
    /// The cycles of the block before the instruction.
    pub cycles: u32,
}

/// Cycles of a block: at most 2^23 - 1; more saturate there.
///
/// An access carries the block's cycles after an instruction's start as its access word, and the code takes them off
/// the budget and gives them back by a sign-extended 32-bit immediate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockCycles(u32);

impl BlockCycles {
    /// The most cycles there are, 2^23 - 1.
    pub const MAX: Self = Self((1 << 23) - 1);

    /// `cycles`, or [`BlockCycles::MAX`] if there are more.
    #[must_use]
    pub const fn new(cycles: u32) -> Self {
        if cycles > Self::MAX.0 {
            Self::MAX
        } else {
            Self(cycles)
        }
    }

    /// The number of cycles.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<BlockCycles> for u32 {
    fn from(cycles: BlockCycles) -> Self {
        cycles.get()
    }
}

/// An instruction boundary of a stepping version, at its check of the deadline ([`BlockOut::step`]): where a run whose
/// deadline falls there leaves, and where a run that starts at its key enters the version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Boundary {
    /// The offset in the version's code of its check, where a run enters.
    pub code: u32,
    /// The block's cycles before the boundary.
    pub cycles: BlockCycles,
    /// The address of the instruction after the boundary.
    pub pc: u32,
    /// The architecture's key word of a block that starts there: with the pc, the key of the boundary.
    pub word: u32,
}

/// The engine's layout of the context and the addresses a block's code reaches, as the engine gives them; each offset
/// is from the context's base, which the stack pointer is at depth 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The offset of the `u32` pc an exit leaves.
    pub pc: i32,
    /// The offset of the `u32` [`ExitReason`].
    pub reason: i32,
    /// The offset of the `u64` address an unchained exit leaves: just past its patch site, a 5-byte NOP the engine
    /// overwrites with `jmp rel32`; a partial exit leaves the address past its own patch site, likewise.
    pub patch: i32,
    /// The offset of the indirect table: entries of 16 bytes, a `u32` pc and the `u64` address of its block at 8.
    pub table: i32,
    /// The number of entries of the indirect table, less one: a power of two less one.
    pub table_mask: u32,
    /// The address of the exit stub.
    pub exit: usize,
    /// The addresses of the engine's access of each form, `extern "C" fn(context, address: u32, access word: u64, value:
    /// u32, budget: i64) -> u64`: every load and store of the code. The access word is a `u64`, which the code passes
    /// zero-extended in rdx.
    pub access: AccessTable,
    /// The offset of the `u64` address of the exit of a change of code ([`BlockOut::changed_exit`]) that an access which
    /// may change translated code writes before its call, 0 where its instruction has none: the engine patches a jump to
    /// it over the end of the access's instruction where the access changed translated code (`patched-exit`), or, where
    /// it is 0, empties the indirect table.
    pub changed_exit: i32,
    /// Whether a load may change translated code too: a target of the chip that backs bytes has a range with a read callback
    /// ([`Bus::READS_CHANGE`](crate::memory::Bus::READS_CHANGE)). A load then passes its exit as a store does.
    pub reads_change: bool,
    /// Whether an access may end the core's run ([`Bus::ENDS_RUNS`](crate::memory::Bus::ENDS_RUNS)) or ask for the
    /// engine at the boundary after its instruction, as a store of one of the core's own registers does
    /// ([`Translate::OWN`]): then the helpers' result has the bits [`SLOW_ENDED`] where it did, which lead into the
    /// cold copy of its instruction. The code takes both alike: an access that ended the run is either.
    pub ends_runs: bool,
    /// The offset of the `u32` boundary's word an exit after such a store leaves.
    pub word: i32,
    /// The offset of the [`Resume`] an access that ended the run inside a block leaves ([`ExitReason::Resume`]).
    pub resume: i32,
    /// The host registers of the map that a call doesn't keep, which an access saves.
    pub saved: Vec<MapReg>,
    /// The chip's memories, the plain ranges of 64 KiB or more that the code tests itself, in the order it tests them:
    /// read-write first, then the larger before the smaller (specs/architecture/access-site.md, "The map").
    pub map: Vec<MapRange>,
    /// The context's words of the routines of the chip's small plain ranges, none where it has none.
    pub routines: Option<RoutineSlots>,
    /// How the code writes an FP operation.
    pub fp: FpForm,
    /// The offset from the context's base of the limits that the code compares with, on a chip that lists an interceptor
    /// ([`Chip::INTERCEPTORS`](crate::memory::Chip::INTERCEPTORS)): for each memory of [`Layout::map`], for reads and
    /// then for writes, a `u32` for each width and one for a frame ([`BlockOut::FRAME`]). `None` on every other chip,
    /// whose limits are immediates of the code.
    pub limits: Option<i32>,
}

/// How the translator writes an FP operation, by what it asks of the host's CPU, the most first.
///
/// A native path is an SSE operation behind a guard, with the architecture's soft float behind the guard
/// (specs/architecture/floating-point.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FpForm {
    /// Native, with FMA and F16C.
    Fma,
    /// Native, without them: a fused operation in double precision, a half-precision one by the soft float.
    NoFma,
    /// By the soft float alone: the tests' form.
    Soft,
}

/// A memory of the chip as the code tests it: its guest addresses, its access, and where its host address lies.
///
/// A read of an access's offset `o` in it is served where `o <= len - bytes`, its last byte in the range's bytes; a
/// write where `o` lies below the block's write limit of its width ([`BlockOut::write_limit`]), below the code
/// translated from its targets. On a chip whose limits lie in the context ([`Layout::limits`]) either is served where
/// `o` lies below its limit there ([`BlockOut::limit_at`]), which keeps it below the interceptors' ranges too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapRange {
    /// The guest address of the first byte.
    pub base: u32,
    /// The bytes, at least 64 KiB.
    pub len: u32,
    /// Its access: a range plain for reads alone serves no write.
    pub access: MapAccess,
    /// The context offset of the `u64` host address of its first byte, which the code reads its bytes at.
    pub host: i32,
}

impl MapRange {
    /// The index of `width` in the limits.
    #[must_use]
    pub const fn limit(width: Width) -> usize {
        match width {
            Width::W8 => 0,
            Width::W16 => 1,
            Width::W32 => 2,
        }
    }
}

/// The context offsets of the `u64` addresses of the routines of the chip's small plain ranges.
///
/// One per direction and width ([`MapRange::limit`]). A routine takes the address in eax and a store's value in edx; it clobbers rax, rcx, rdx, and the
/// host flags; it returns with CF set where it served the access, a load's value in eax zero-extended, and with CF
/// clear, eax and edx as they came, where the access goes on to the helper.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoutineSlots {
    /// The loads'.
    pub read: [i32; 3],
    /// The stores'.
    pub write: [i32; 3],
}

/// The code bytes a [`BlockOut`] reserves: more than the largest block of a chip with one read-write memory, the
/// Armv8-M cap of 48 of its longest emitter, whose stepping version takes 162 252 bytes there. Each further memory adds
/// about 21 KB, so a larger block than it holds is possible: its first compile then grows the buffer, which allocates.
const CODE_BYTES: usize = 256 << 10;

/// The dynamic labels, the relocations, and the exits a [`BlockOut`] reserves: about three times what a block of the
/// largest size writes (48 `STMDB` of 14 registers, each access three labels and four jumps: under 3 000), which the
/// engine's compile test checks.
const LABELS: usize = 8 << 10;

/// The local labels, and the references to them, a [`BlockOut`] reserves: 8 of each an instruction of a block of the
/// largest size. The architecture's allocation test checks that 48 of any one instruction, from samples of every
/// encoding, fit: 5 labels and 6 references an instruction are the least that pass it. The labels are in a map by their
/// name and their number among those of the name, which the block's end empties.
const LOCALS: usize = 8 * 48;

/// A finished block's bytes, taken out of its assembler. The wrapper is there because dynasmrt's `drain` returns
/// an opaque iterator, no `ExactSizeIterator`; its hint, that of a `Vec`'s `Drain`, is exact, which
/// `ExactSizeIterator::len` asserts.
struct Bytes<I>(I);

impl<I: Iterator<Item = u8>> Iterator for Bytes<I> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        self.0.next()
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}

impl<I: Iterator<Item = u8>> ExactSizeIterator for Bytes<I> {}

/// The bit of an access's result that says the access faulted; the value is in the low 32 bits.
pub const SLOW_FAULT: u64 = 1 << 32;

/// The bits of an access's result that say the access ended the core's run, or asked for the engine at the boundary
/// after its instruction ([`Translate::write_own`]); the value is in the low 32 bits.
///
/// They are the fault's bit and the one above it, so that the slow path's one test of the fault's bit takes both, and
/// its cold path tells them apart ([`Layout::ends_runs`]).
pub const SLOW_ENDED: u64 = SLOW_FAULT | 1 << 33;

/// Whether an access reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    /// A load.
    Read,
    /// A store.
    Write,
}

/// The form of an access: its width, its direction, and the alignment it asks of the core, which the call site and the
/// engine's access of that form share.
///
/// ```
/// use sim::Align;
/// use sim::memory::Width;
/// use sim::{AccessForm, Direction};
///
/// let form = AccessForm::new(Width::W16, Direction::Write, Align::Natural);
/// assert_eq!((form.width(), form.direction(), form.align()), (Width::W16, Direction::Write, Align::Natural));
/// // A byte is always aligned.
/// let byte = |align| AccessForm::new(Width::W8, Direction::Read, align);
/// assert_eq!(byte(Align::Natural), byte(Align::Any));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AccessForm {
    width: Width,
    direction: Direction,
    align: Align,
}

impl AccessForm {
    /// Every form, once, in the order of an [`AccessTable`].
    pub const ALL: [Self; 10] = [
        Self::new(Width::W8, Direction::Read, Align::Any),
        Self::new(Width::W8, Direction::Write, Align::Any),
        Self::new(Width::W16, Direction::Read, Align::Any),
        Self::new(Width::W16, Direction::Read, Align::Natural),
        Self::new(Width::W16, Direction::Write, Align::Any),
        Self::new(Width::W16, Direction::Write, Align::Natural),
        Self::new(Width::W32, Direction::Read, Align::Any),
        Self::new(Width::W32, Direction::Read, Align::Natural),
        Self::new(Width::W32, Direction::Write, Align::Any),
        Self::new(Width::W32, Direction::Write, Align::Natural),
    ];

    /// The form of an access of `width` that `direction` says, and that asks `align` of the core; a byte's is
    /// [`Align::Any`], the one alignment it has.
    #[must_use]
    pub const fn new(width: Width, direction: Direction, align: Align) -> Self {
        let align = match width {
            Width::W8 => Align::Any,
            Width::W16 | Width::W32 => align,
        };
        Self {
            width,
            direction,
            align,
        }
    }

    /// The width.
    #[must_use]
    pub const fn width(self) -> Width {
        self.width
    }

    /// Whether it reads or writes.
    #[must_use]
    pub const fn direction(self) -> Direction {
        self.direction
    }

    /// What it asks of the core's alignment.
    #[must_use]
    pub const fn align(self) -> Align {
        self.align
    }

    /// Its place in [`AccessForm::ALL`].
    const fn index(self) -> usize {
        let write = matches!(self.direction, Direction::Write) as usize;
        let natural = matches!(self.align, Align::Natural) as usize;
        match self.width {
            Width::W8 => write,
            Width::W16 => 2 + 2 * write + natural,
            Width::W32 => 6 + 2 * write + natural,
        }
    }
}

/// The address of the engine's access of each form.
///
/// ```
/// use sim::{AccessForm, AccessTable};
///
/// let table = AccessTable::new([0, 10, 20, 30, 40, 50, 60, 70, 80, 90]);
/// assert_eq!(table.address(AccessForm::ALL[3]), 30);
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccessTable([usize; 10]);

impl AccessTable {
    /// The table of `addresses`, one per form of [`AccessForm::ALL`], in its order.
    #[must_use]
    pub const fn new(addresses: [usize; 10]) -> Self {
        Self(addresses)
    }

    /// The address of the access of `form`.
    #[must_use]
    pub const fn address(&self, form: AccessForm) -> usize {
        self.0[form.index()]
    }
}

/// The code of a path to the exit the block writes after its hot code.
#[derive(Clone, Copy, Debug)]
enum Cold {
    /// A partial exit at the pc: its patch site, a 5-byte NOP, where the check's jump leads, then the max given back.
    Partial(ColdLabel, u32),
    /// The deadline reached at a boundary of a stepping version: the exit to the pc after the cycles.
    Step(ColdLabel, u32, u32),
    /// An unchained exit to the pc, its patch site, a 5-byte NOP, just before the second label.
    Unchained(ColdLabel, u32, DynamicLabel),
    /// A miss of the indirect table, the pc in eax.
    Miss(ColdLabel),
    /// A fault of an access, which drops its label's depth before its exit; where an access may end the run, first the
    /// test of the end's bit, whose path leads to the third label with the value in eax, or back to the second, after
    /// the access, where its instruction has no copy.
    Fault(ColdLabel, FaultExit, Option<Ending>),
    /// The block's one tail of the exits after an access that ended the run, at depth 0, the pc in the context.
    ResumeTail(DynamicLabel),
    /// The entry of the cold copy after an access at the depth, the label's: where the engine enters it.
    Entry(Depth, DynamicLabel),
    /// A change of translated code: the exit to the pc after the cycles, the boundary's word in the context, after it
    /// drops its label's depth; written after a jump to the boundary at the third label, which never runs.
    Changed(ColdLabel, Changed, DynamicLabel),
}

/// Where a store that changed translated code leaves: the next instruction's address, the block's cycles before it,
/// and the word of the boundary there.
#[derive(Clone, Copy, Debug)]
struct Changed {
    pc: u32,
    cycles: u32,
    word: u32,
}

/// The bytes the code took off the stack pointer below the context's base: its open stages and an access's pushes.
/// Only [`BlockOut`] changes it, as it writes the code that moves the stack pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Depth(i32);

/// A label of a cold path, which the block writes after its hot code, and the depth of the code it was made in: the
/// code that jumps to it. [`BlockOut::bind_cold`] writes the path at that depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColdLabel {
    label: DynamicLabel,
    depth: Depth,
}

impl ColdLabel {
    /// The label, which the hot code jumps to.
    #[must_use]
    pub const fn label(self) -> DynamicLabel {
        self.label
    }
}

/// An open stage: [`BlockOut::STAGE`] bytes below the stack pointer, which only [`BlockOut::stage`] opens and only
/// [`BlockOut::unstage`] closes.
#[derive(Debug)]
#[must_use = "a stage stays open until `BlockOut::unstage` takes it"]
pub struct Stage(());

/// The code a [`BlockOut`] writes that changes the host flags, which each of its methods that writes it says.
#[derive(Debug)]
struct Clobbers<'a>(&'a mut Assembler);

impl Assemble for Clobbers<'_> {
    fn assembler(&mut self) -> &mut Assembler {
        self.0
    }
}

impl AssembleFlags for Clobbers<'_> {}

/// The code of one block as the architecture writes it: the assembler, the exits, the accesses, and the layout of the
/// context.
#[derive(Debug)]
pub struct BlockOut {
    asm: Assembler,
    layout: Layout,
    cold: Vec<Cold>,
    /// The cycles of the block's most expensive exit.
    max: BlockCycles,
    boundaries: Vec<Boundary>,
    /// The depth of the code written next.
    depth: Depth,
    /// Per memory of the map, the write limits per width of the code written next ([`BlockOut::write_limit`]).
    write_limits: Vec<[u32; 3]>,
    /// Where the next access leads where it ended the run ([`BlockOut::end_at`]).
    ended: Option<EndTo>,
    /// The offsets of the entries of a cold copy, in the order of its accesses ([`BlockOut::entries`]).
    entries: Vec<u32>,
    /// The block's tail of the exits after an access that ended the run, once one needs it.
    tail: Option<DynamicLabel>,
}

/// Where the path of an access that ended the run leads ([`Layout::ends_runs`]).
#[derive(Clone, Copy, Debug)]
enum Ending {
    /// Back after the access, where its instruction has no copy: an exception's frame.
    Back(DynamicLabel),
    /// As the access's [`EndTo`] says.
    To(EndTo),
}

/// `dynasm!` for x86-64 into `$asm`.
macro_rules! x64 {
    ($asm:expr; $($t:tt)*) => {
        dynasm!($asm ; .arch x64 ; $($t)*)
    };
}

impl BlockOut {
    /// The register that reaches the engine's context: the stack pointer, the context's base less the stack's depth.
    /// The context lies above the code's stack, which the code and the Rust it calls run on.
    pub const CONTEXT: HostReg = HostReg::Rsp;

    /// The register that holds the address of the state.
    pub const STATE: HostReg = HostReg::R14;

    /// The register that holds the budget while the code runs: the cycles left before the deadline, less one, and less
    /// the max of the block that runs. The engine's stubs load it from the context and store it back.
    pub const BUDGET: HostReg = HostReg::R15;

    /// The bytes of a stage, [`BlockOut::stage`]: 16 words, which keep the stack aligned to 16.
    pub const STAGE: i32 = 64;

    /// The bytes of the eight words that an exception's entry stores and its return loads by one test.
    pub const FRAME: u32 = 32;

    /// The blocks written with the engine's `layout`, their buffers reserved for a block of the largest size an
    /// architecture writes, every write limit 0 until [`BlockOut::set_write_limits`]. Block code uses only relative
    /// relocations: it runs at any address.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        Self {
            asm: Assembler::new_with_capacity(0, CODE_BYTES, LOCALS, 0, LABELS, LOCALS, LABELS),
            write_limits: vec![[0; 3]; layout.map.len()],
            layout,
            cold: Vec::with_capacity(LABELS),
            max: BlockCycles::MAX,
            boundaries: Vec::with_capacity(LABELS),
            depth: Depth(0),
            ended: None,
            entries: Vec::with_capacity(LOCALS),
            tail: None,
        }
    }

    /// Makes the block ready for the next one: forgets the code, the labels, the relocations, and the exits written
    /// since the last [`BlockOut::finish`], or since an error of it, and keeps their buffers.
    pub fn clear(&mut self) {
        self.cold.clear();
        self.boundaries.clear();
        self.max = BlockCycles::MAX;
        self.depth = Depth(0);
        // #[gamma::skip(stmt.delete_assign, reason = "finish() resets it again")]
        self.ended = None;
        self.entries.clear();
        // #[gamma::skip(stmt.delete_assign, reason = "finish() resets it again")]
        self.tail = None;
        // Each failed drain drops what failed it: the error the assembler held, the static relocations, or the dynamic
        // ones, in that order; the fourth drain succeeds at the latest.
        while self.asm.drain().is_err() {}
    }

    /// Whether a load may change translated code, as the layout says ([`Layout::reads_change`]).
    #[must_use]
    pub const fn reads_change(&self) -> bool {
        self.layout.reads_change
    }

    /// How the code writes an FP operation, as the layout says ([`Layout::fp`]).
    #[must_use]
    pub const fn fp(&self) -> FpForm {
        self.layout.fp
    }

    /// Whether an access may end the core's run or ask for the engine, as the layout says ([`Layout::ends_runs`]):
    /// every instruction with an access then has a cold copy, which the access's end leads into.
    #[must_use]
    pub const fn ends_runs(&self) -> bool {
        self.layout.ends_runs
    }

    /// The chip's memories, in the order the code tests them ([`Layout::map`]).
    #[must_use]
    pub fn map(&self) -> &[MapRange] {
        &self.layout.map
    }

    /// The context's words of the routines of the chip's small plain ranges, none where it has none.
    #[must_use]
    pub const fn routines(&self) -> Option<RoutineSlots> {
        self.layout.routines
    }

    /// Sets the write limits of the code written next: per memory of the map, in its order, per width
    /// ([`MapRange::limit`]); a memory past `limits` keeps its own. The engine sets them where they changed, since a
    /// limit falls while the code a core runs grows (specs/architecture/access-site.md, "The write limits and the
    /// lowering").
    pub fn set_write_limits(&mut self, limits: &[[u32; 3]]) {
        for (to, from) in self.write_limits.iter_mut().zip(limits) {
            *to = *from;
        }
    }

    /// The write limit of memory `k` of the map for `width`, an immediate of the code: a write at offset `o` is served
    /// where `o < limit`; 0, none served, for a memory past the map. On a chip whose limits lie in the context the code
    /// compares with [`BlockOut::limit_at`] instead.
    #[must_use]
    pub fn write_limit(&self, k: usize, width: Width) -> u32 {
        self.write_limits
            .get(k)
            .map_or(0, |limits| limits[MapRange::limit(width)])
    }

    /// The displacement from the stack pointer of the limit of memory `k` of the map for an access of `width` in
    /// `direction`: the `u32` that its offset into the memory must lie below to be taken inline. It keeps the access
    /// below the lowest range that an interceptor configured in the memory for the direction, and a write below the
    /// translated code. `None` on a chip whose limits are immediates: a read's is the memory's end, a write's
    /// [`BlockOut::write_limit`].
    #[must_use]
    pub fn limit_at(&self, k: usize, direction: Direction, width: Width) -> Option<i32> {
        self.limit_word((k, direction), MapRange::limit(width))
    }

    /// [`BlockOut::limit_at`] for [`BlockOut::FRAME`] bytes, the offset their first byte's.
    #[must_use]
    pub fn frame_limit_at(&self, k: usize, direction: Direction) -> Option<i32> {
        self.limit_word((k, direction), 3)
    }

    /// The displacement of the word `size` of the limits of a memory and a direction: a width's ([`MapRange::limit`]), or
    /// after them a frame's.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "a memory of the map, of which a context holds a few: its words' offsets fit an i32"
    )]
    fn limit_word(&self, (k, direction): (usize, Direction), size: usize) -> Option<i32> {
        let word = 8 * k + 4 * usize::from(direction == Direction::Write) + size;
        let limits = self.layout.limits?;
        Some(self.context_at(limits + 4 * word as i32))
    }

    /// The displacement from the stack pointer of the context's byte `offset`, at the depth of the code written next.
    #[must_use]
    pub const fn context_at(&self, offset: i32) -> i32 {
        offset + self.depth.0
    }

    /// The assembler.
    pub const fn asm(&mut self) -> &mut Assembler {
        &mut self.asm
    }

    /// Opens a stage of [`BlockOut::STAGE`] bytes at `[rsp]`, `lea rsp, [rsp - 64]`: the code after it reaches the
    /// context past it, until [`BlockOut::unstage`] takes the stage.
    #[inline]
    pub fn stage(&mut self) -> Stage {
        self.move_stack(-Self::STAGE);
        Stage(())
    }

    /// Closes `stage`, `lea rsp, [rsp + 64]`.
    #[inline]
    pub fn unstage(&mut self, stage: Stage) {
        drop(stage);
        self.move_stack(Self::STAGE);
    }

    /// `lea rsp, [rsp + bytes]` for a stage, `bytes` plus or minus [`BlockOut::STAGE`], and the depth that follows.
    fn move_stack(&mut self, bytes: i32) {
        self.depth = Depth(self.depth.0 - bytes);
        let bytes = bytes.to_le_bytes()[0].cast_signed();
        x64!(self.asm ; lea rsp, [BYTE rsp + bytes]);
    }

    /// A label of a cold path, made at the depth of the code written next, which jumps to it.
    #[inline]
    pub fn cold_label(&mut self) -> ColdLabel {
        ColdLabel {
            label: self.asm.new_dynamic_label(),
            depth: self.depth,
        }
    }

    /// Defines `cold` here, at the start of its cold path, which is written at the depth its label was made at.
    #[inline]
    pub fn bind_cold(&mut self, cold: ColdLabel) {
        self.depth = cold.depth;
        x64!(self.asm ; =>cold.label);
    }

    /// Writes `exit` at depth 0, the depth dropped first, `lea rsp, [rsp + depth]`; the code after it, which a jump
    /// reaches, stays at the depth.
    fn at_base(&mut self, exit: impl FnOnce(&mut Self)) {
        let depth = self.depth;
        match (depth.0, i8::try_from(depth.0)) {
            (0, _) => {}
            (_, Ok(short)) => x64!(self.asm ; lea rsp, [BYTE rsp + short]),
            (up, Err(_)) => x64!(self.asm ; lea rsp, [rsp + up]),
        }
        self.depth = Depth(0);
        exit(self);
        self.depth = depth;
    }

    /// The displacement from [`BlockOut::STATE`] of the state's field at byte `offset`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "a core's state is a few hundred bytes: its offsets fit an i32"
    )]
    pub const fn field(offset: usize) -> i32 {
        offset as i32
    }

    /// The cycles of the block's most expensive exit, until [`BlockOut::begin`] the most there are.
    #[must_use]
    pub const fn max(&self) -> BlockCycles {
        self.max
    }

    /// The boundaries of a stepping version, in the order of their cycles; none in a block.
    #[must_use]
    pub fn boundaries(&self) -> &[Boundary] {
        &self.boundaries
    }

    /// The offset in the block's code of what is written next.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a block is smaller than its arena, which is smaller than 2 GiB"
    )]
    pub fn offset(&self) -> u32 {
        self.asm.offset().0 as u32
    }

    /// Starts the block at the pc `pc`, whose most expensive exit costs `max`: the first code of a block, its check of
    /// the budget. Clobbers the host flags.
    pub fn begin(&mut self, pc: u32, max: BlockCycles) {
        self.max = max;
        let partial = self.cold_label();
        self.change_budget(Alu::Sub, max);
        x64!(self.asm ; js =>partial.label);
        self.cold.push(Cold::Partial(partial, pc));
    }

    /// Starts the stepping version of a block whose most expensive exit costs `max`: no code, since a run enters it with
    /// the block's max, or the rest of it, taken off the budget already; its first boundary ([`BlockOut::step`]) checks
    /// the deadline.
    pub const fn begin_stepping(&mut self, max: BlockCycles) {
        self.max = max;
    }

    /// What `cycles` of the block cost less than its max.
    fn less_than_max(&self, cycles: u32) -> u32 {
        let spent = BlockCycles::new(cycles).get();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: exit-within-max (no exit of a block costs more than its max)"
        )]
        self.max
            .get()
            .checked_sub(spent)
            .expect("an exit costs at most the block's max")
    }

    /// Gives back what `cycles` of the block cost less than its max. Clobbers the host flags.
    fn give_back(&mut self, cycles: u32) {
        let back = self.less_than_max(cycles);
        if back > 0 {
            self.change_budget(Alu::Add, BlockCycles::new(back));
        }
    }

    /// `cycles` added to the budget's register (`Alu::Add`) or taken off it (`Alu::Sub`), in its shortest form: as 8 bits
    /// if they fit, which dynasm can't take for an immediate known only at run time. Clobbers the host flags.
    fn change_budget(&mut self, change: Alu, cycles: BlockCycles) {
        let cycles = cycles.get().cast_signed();
        enc::alu_imm(
            &mut Clobbers(&mut self.asm),
            change,
            Size::Qword,
            Self::BUDGET,
            cycles,
        );
    }

    /// The boundary of a stepping version in front of the instruction at `pc`, after `cycles` of the block, `word` the
    /// key's there, the state whole: its check of the deadline, `cmp r15, cycles - max` and `jl` to the exit that gives
    /// back what the cycles cost less than the max and leaves at `pc` with [`ExitReason::Step`]. Clobbers the host
    /// flags.
    pub fn step(&mut self, pc: u32, cycles: u32, word: u32) {
        let (code, label) = (self.offset(), self.cold_label());
        let cycles = BlockCycles::new(cycles);
        self.boundaries.push(Boundary {
            code,
            cycles,
            pc,
            word,
        });
        let rest = self.less_than_max(cycles.get()).cast_signed();
        enc::alu_imm(
            &mut Clobbers(&mut self.asm),
            Alu::Cmp,
            Size::Qword,
            Self::BUDGET,
            -rest,
        );
        x64!(self.asm ; jl =>label.label);
        self.cold.push(Cold::Step(label, pc, cycles.get()));
    }

    /// Leaves for the engine with `reason` at the pc `pc`, at depth 0.
    fn leave_at(&mut self, pc: u32, reason: ExitReason) {
        let at = self.layout.pc;
        x64!(self.asm ; mov DWORD [rsp + at], pc.cast_signed());
        self.leave(reason);
    }

    /// Leaves for the engine with `reason` at the pc in `target`, at depth 0. Clobbers rax.
    fn leave_to(&mut self, target: HostReg, reason: ExitReason) {
        self.move_to_eax(target);
        let pc = self.layout.pc;
        x64!(self.asm ; mov DWORD [rsp + pc], eax);
        self.leave(reason);
    }

    /// Leaves for the engine with `reason`, the pc already in the context, at depth 0: the exit stub finds the context
    /// at the stack pointer.
    fn leave(&mut self, reason: ExitReason) {
        let (at, exit) = (self.layout.reason, self.layout.exit as u64);
        x64!(self.asm
            ; mov DWORD [rsp + at], reason as i32
            ; mov rcx, QWORD exit.cast_signed()
            ; jmp rcx
        );
    }

    /// The exit to the pc `target` after `cycles` of the block, the state holding the rest of its key: the patch site,
    /// a 5-byte NOP, then a jump to the unchained exit; the engine writes a jump to the target over the NOP at the
    /// exit's first use, so the site holds no branch the host ran before. Clobbers the host flags.
    pub fn exit_direct(&mut self, target: u32, cycles: u32) {
        self.at_base(|out| {
            out.give_back(cycles);
            out.chainable(target);
        });
    }

    /// A patch site at depth 0, a 5-byte NOP, then a jump to the unchained exit, which leaves `at` in the context; the
    /// engine writes a jump to the block of the state over the NOP at its first use.
    fn chainable(&mut self, at: u32) {
        let (unchained, after) = (self.cold_label(), self.asm.new_dynamic_label());
        // invariant-not-enforced: nop-exit (crates/sim-engine/src/arena.rs): the 5 bytes before `after` are the NOP
        // until the chain.
        // By reference: extended by value, the bytes made LLVM stop inlining dynasmrt's `write_value` into
        // `VecAssembler::drain`, the Rust of every benchmark's window +1.1 to +1.9 % (FAILED_APPROACHES.md).
        self.asm.extend(&NOP5);
        x64!(self.asm ; =>after ; jmp =>unchained.label);
        self.cold.push(Cold::Unchained(unchained, at, after));
    }

    /// The exit to the address in `target` after `cycles` of the block: through the indirect table, by the pc alone; a
    /// miss returns to the engine. Clobbers rax, rcx, and the host flags.
    pub fn exit_indirect(&mut self, target: HostReg, cycles: u32) {
        self.at_base(|out| {
            let miss = out.cold_label();
            out.move_to_eax(target);
            out.give_back(cycles);
            let (table, mask) = (out.layout.table, out.layout.table_mask.cast_signed());
            x64!(out.asm
                ; mov ecx, eax
                ; shr ecx, 1
                ; and ecx, mask
                ; shl ecx, 4
                ; cmp DWORD [rsp + rcx + table], eax
                ; jne =>miss.label
                ; jmp QWORD [rsp + rcx + table + 8]
            );
            out.cold.push(Cold::Miss(miss));
        });
    }

    /// The exit of a raise after `cycles` of the block. Clobbers rax, rcx, and the host flags.
    pub fn exit_raise(&mut self, kind: Raise, cycles: u32) {
        self.at_base(|out| {
            out.give_back(cycles);
            match kind {
                Raise::Exception(at) => out.chainable(at),
                Raise::Target(target) => out.leave_to(target, ExitReason::Lookup),
                Raise::State(at) => out.leave_at(at, ExitReason::State),
                Raise::StateAt(target) => out.leave_to(target, ExitReason::State),
            }
        });
    }

    /// The exit of the cold copy of an instruction whose access ended the run or asked for the engine
    /// ([`Layout::ends_runs`]), after `cycles` of the block, to the pc `at` names, `word` the boundary's, from which
    /// [`Translate::stopped`] completes the state: the engine ends the run there or asks what the core does
    /// ([`ExitReason::Ended`]). Clobbers rax, rcx, and the host flags.
    pub fn exit_ended(&mut self, at: EndAt, cycles: u32, word: u32) {
        self.at_base(|out| {
            let at_word = out.layout.word;
            x64!(out.asm ; mov DWORD [rsp + at_word], word.cast_signed());
            out.give_back(cycles);
            match at {
                EndAt::Pc(pc) => out.leave_at(pc, ExitReason::Ended),
                EndAt::Reg(target) => {
                    // #[gamma::skip(stmt.delete_call, reason = "the human's decision (2026-12-15): deleting or changing a cold copy's end exit makes the copy leave by its raise exit, and the next run goes on from the same state; no test can observe the difference")]
                    out.move_to_eax(target);
                    let pc = out.layout.pc;
                    x64!(out.asm ; mov DWORD [rsp + pc], eax);
                    out.leave(ExitReason::Ended);
                }
            }
        });
    }

    /// Calls `f`, a function of the architecture `I`, with the state in rdi and `arg` in esi: the map's registers a
    /// call doesn't keep saved around it, the stack aligned to 16. `f` reads and writes only the state: the code
    /// stores into it what `f` reads of the map's registers before the call, and loads what `f` writes of them after
    /// it. Clobbers rax, rcx, rdx, the xmm registers, and the host flags; keeps the map. A panic in `f` aborts.
    pub fn call_state<I: Translate>(&mut self, f: extern "C" fn(&mut I::State, u32), arg: u32) {
        let pad = self.push_saved();
        let (state, function) = (
            Self::STATE.id(),
            (f as *const ()).expose_provenance() as u64,
        );
        x64!(self.asm
            ; mov rdi, Rq(state)
            ; mov esi, arg.cast_signed()
            ; mov rax, QWORD function.cast_signed()
            ; call rax
        );
        self.pop_saved(pad);
    }

    /// Calls `f` with the values of `args`, the map's registers a call doesn't keep saved around it, the stack aligned to
    /// 16; its result is in rax. `f` reaches no state. Clobbers rax, rcx, rdx, the xmm registers, and the host flags;
    /// keeps the map. A panic in `f` aborts.
    pub fn call_value(&mut self, f: extern "C" fn(u32, u32, u32, u32) -> u64, args: [Arg; 4]) {
        let pad = self.push_saved();
        let registers = [HostReg::Rdi, HostReg::Rsi, HostReg::Rdx, HostReg::Rcx];
        for (to, arg) in registers.into_iter().zip(args) {
            match arg {
                Arg::Field(at) => {
                    let field = enc::Mem::base(Self::STATE, at);
                    enc::load(&mut self.asm, Size::Dword, to, field);
                }
                Arg::Imm(value) => enc::mov_imm(&mut self.asm, to, value.cast_signed()),
            }
        }
        let function = (f as *const ()).expose_provenance() as u64;
        x64!(self.asm ; mov rax, QWORD function.cast_signed() ; call rax);
        self.pop_saved(pad);
    }

    /// Pushes the map's registers a call doesn't keep, and pads the stack to 16 where they are odd; the pad.
    fn push_saved(&mut self) -> i32 {
        for r in &self.layout.saved {
            x64!(self.asm ; push Rq(r.host().id()));
        }
        // An odd number of pushes leaves the stack 8 bytes off 16.
        let pad = if self.layout.saved.len() % 2 == 1 {
            8
        } else {
            0
        };
        if pad != 0 {
            x64!(self.asm ; lea rsp, [rsp - 8]);
        }
        pad
    }

    /// Drops the pad and pops what [`BlockOut::push_saved`] pushed.
    fn pop_saved(&mut self, pad: i32) {
        if pad != 0 {
            x64!(self.asm ; lea rsp, [rsp + 8]);
        }
        for r in self.layout.saved.iter().rev() {
            x64!(self.asm ; pop Rq(r.host().id()));
        }
    }

    /// `mov eax, target` unless it is eax.
    fn move_to_eax(&mut self, target: HostReg) {
        if target != HostReg::Rax {
            enc::mov(&mut self.asm, HostReg::Rax, target);
        }
    }

    /// A load of `width` from the address in eax into eax, zero-extended, through the core's alignment and the chip;
    /// a fault stops the run at `fault`. Clobbers rcx, rdx, and the host flags; keeps the map.
    pub fn read(&mut self, width: Width, align: Align, fault: FaultExit) {
        self.call(AccessForm::new(width, Direction::Read, align), fault);
    }

    /// A store of the low `width` bytes of edx at the address in eax, through the core's alignment and the chip, with no
    /// exit of a change of code ([`BlockOut::access_then`] of none): where it changes translated code, the engine patches
    /// no exit and empties the indirect table, so that an exit through the table returns to the engine. A fault stops
    /// the run at `fault`. Clobbers rax, rcx, rdx, and the host flags; keeps the map.
    pub fn write(&mut self, width: Width, align: Align, fault: FaultExit) {
        self.access_then(AccessForm::new(width, Direction::Write, align), fault, None);
    }

    /// An access of `form` that may change translated code, a store of the low bytes of edx or a load into eax, at the
    /// address in eax, through the core's alignment and the chip; a fault stops the run at `fault`. Before its call it
    /// writes into the context the address of `then`, its instruction's exit of a change of code
    /// ([`BlockOut::changed_exit`]), 0 where none. Clobbers rax, rcx, rdx, and the host flags; keeps the map.
    pub fn access_then(&mut self, form: AccessForm, fault: FaultExit, then: Option<DynamicLabel>) {
        let at = self.layout.changed_exit + self.depth.0;
        if let Some(then) = then {
            x64!(self.asm ; lea rcx, [=>then] ; mov QWORD [rsp + at], rcx);
        } else {
            x64!(self.asm ; mov QWORD [rsp + at], 0);
        }
        if form.direction() == Direction::Write {
            x64!(self.asm ; mov ecx, edx);
        }
        self.call(form, fault);
    }

    /// Where the next access ([`BlockOut::read`], [`BlockOut::write`], [`BlockOut::access_then`]) leads where it ended
    /// the run ([`Layout::ends_runs`]): to `ended`, the place after the same access in the cold copy of its instruction,
    /// with the value in eax; none, where its instruction has no copy, back after the access. Only that access takes it.
    pub const fn end_at(&mut self, ended: Option<EndTo>) {
        self.ended = ended;
    }

    /// The entry of the cold copy being written after its access at the code written next, which goes on at `resume`:
    /// written after the copy's code, at depth 0, where the engine enters it, it opens the depth of the access, puts the
    /// stage and the value back that the block's end path saved ([`Resume`]), and jumps to `resume`. Its offset is the
    /// next of [`BlockOut::entries`].
    pub fn entry(&mut self, resume: DynamicLabel) {
        self.cold.push(Cold::Entry(self.depth, resume));
    }

    /// The offsets of the entries of the cold copy written last, in the order of its accesses.
    #[must_use]
    pub fn entries(&self) -> &[u32] {
        &self.entries
    }

    /// The call of the engine's access of `form` with the address in eax, a store's value in ecx, the budget in r8, the
    /// context's base in rdi, the stack pointer plus the depth and the call's pushes, and the access word in rdx as 64
    /// bits: the block's max less its cycles before `fault`'s instruction, so that the cycle at which the instruction
    /// starts is the cycle at which the budget is 0, less the budget, less the word. The map's registers a call doesn't
    /// keep are saved around it, the stack aligned to 16. Where an access may end the run, the result's end leads to
    /// `ended`, else back after the access.
    fn call(&mut self, form: AccessForm, fault: FaultExit) {
        let ended = self.ended.take();
        let word = self.less_than_max(fault.cycles);
        let saved = self.layout.saved.len();
        let pad = self.push_saved();
        // invariant-not-enforced: word-zero-extended (specs/architecture/access-site.md): a 32-bit `mov` clears rdx's
        // upper half (Intel SDM 325462, vol. 1 §3.4.1.1), so the access's `u64` word is the word.
        x64!(self.asm
            ; mov esi, eax
            ; mov edx, DWORD word.cast_signed()
        );
        let pushed = self.depth.0 + 8 * Self::count(saved) + pad;
        match (pushed, i8::try_from(pushed)) {
            (0, _) => x64!(self.asm ; mov rdi, rsp),
            (_, Ok(short)) => x64!(self.asm ; lea rdi, [BYTE rsp + short]),
            (at, Err(_)) => x64!(self.asm ; lea rdi, [rsp + at]),
        }
        let function = self.layout.access.address(form) as u64;
        let budget = Self::BUDGET.id();
        x64!(self.asm
            ; mov r8, Rq(budget)
            ; mov rax, QWORD function.cast_signed()
            ; call rax
        );
        self.pop_saved(pad);
        let label = self.cold_label();
        x64!(self.asm ; bt rax, 32 ; jc =>label.label);
        let end = self.layout.ends_runs.then(|| {
            ended.map_or_else(
                || {
                    let back = self.asm.new_dynamic_label();
                    x64!(self.asm ; =>back);
                    Ending::Back(back)
                },
                Ending::To,
            )
        });
        self.cold.push(Cold::Fault(label, fault, end));
    }

    /// `saved` registers as a count of pushes.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "the map's registers that a call doesn't keep are fewer than the 16 host registers"
    )]
    const fn count(saved: usize) -> i32 {
        saved as i32
    }

    /// The labels of the ends of the instructions whose exits of a change of code the block holds so far, where an
    /// access patches a jump ([`BlockOut::changed_exit`]): the read-only seam of the check that no jump lands inside the
    /// patch.
    pub fn changed_ends(&self) -> impl Iterator<Item = DynamicLabel> + '_ {
        self.cold.iter().filter_map(|cold| match cold {
            Cold::Changed(_, _, end) => Some(*end),
            _ => None,
        })
    }

    /// The exit of a change of code after an instruction that may change translated code, at its boundary, of the
    /// instruction at `pc`, `cycles` of the block before it, of the word `word`: no code here; its label, which the
    /// instruction's accesses pass to the engine's access ([`BlockOut::access_then`]). Where an access of the
    /// instruction changed translated code, the engine patches a jump to the exit over the code here, which the
    /// instruction reaches once its accesses are done; the exit leaves to `pc` with [`ExitReason::CodeChanged`], `word`
    /// in the context, from which [`Translate::stopped`] completes the state with no host flag. The code holds no flag in
    /// the host flags here. The exit is written after a jump to here that never runs.
    pub fn changed_exit(&mut self, pc: u32, cycles: u32, word: u32) -> DynamicLabel {
        let (label, boundary) = (self.cold_label(), self.asm.new_dynamic_label());
        x64!(self.asm ; =>boundary);
        self.cold
            .push(Cold::Changed(label, Changed { pc, cycles, word }, boundary));
        label.label
    }

    /// The path of an access at `exit`'s instruction that ended the run, the value in eax: where `ended` names the copy
    /// being written, a jump there; where it names the copy of the block's instruction, the value and where the copy goes
    /// on saved ([`Resume`]), then the exit to the engine, which enters the copy
    /// ([`ExitReason::Resume`]); where none, back after the access.
    fn end_path(&mut self, exit: FaultExit, ending: Ending) {
        match ending {
            Ending::Back(back) => x64!(self.asm ; mov eax, eax ; jmp =>back),
            Ending::To(EndTo::Label(to)) => x64!(self.asm ; mov eax, eax ; jmp =>to),
            Ending::To(EndTo::Copy { word, access }) => {
                let base = self.context_at(self.layout.resume);
                let at = |field: usize| base + offset(field);
                let site = Resume::site_of(word, access, BlockCycles::new(exit.cycles), self.max);
                let (value, held) = (at(RESUME_VALUE), at(RESUME_SITE));
                x64!(self.asm
                    ; mov DWORD [rsp + value], eax
                    ; mov rcx, QWORD site.cast_signed()
                    ; mov [rsp + held], rcx
                );
                // invariant-not-enforced: stage-stays (specs/architecture/agenda.md): the stage open at the access
                // stays in the code stack until the copy's entry, which nothing between writes, so no word of it is
                // saved.
                let tail = self.resume_tail();
                self.at_base(|out| {
                    let pc = out.layout.pc;
                    x64!(out.asm ; mov DWORD [rsp + pc], exit.pc.cast_signed() ; jmp =>tail);
                });
            }
        }
    }

    /// The block's tail of the exits after an access that ended the run, written once after its cold paths.
    fn resume_tail(&mut self) -> DynamicLabel {
        if let Some(tail) = self.tail {
            return tail;
        }
        let tail = self.asm.new_dynamic_label();
        // #[gamma::skip(stmt.delete_assign, reason = "a second tail label: only the code's size differs")]
        // #[gamma::skip(option.some_to_none, reason = "a second tail label: only the code's size differs")]
        self.tail = Some(tail);
        self.cold.push(Cold::ResumeTail(tail));
        tail
    }

    /// Writes the entry of a copy after an access at `depth`, which goes on at `resume`: its offset in the copy's code
    /// kept ([`BlockOut::entries`]); written at depth 0, the stack at the access's depth again and the value put back.
    fn write_entry(&mut self, depth: Depth, resume: DynamicLabel) {
        self.entries.push(self.offset());
        self.depth = Depth(0);
        // #[gamma::skip(cond.always_true, reason = "a depth is a multiple of 8 bytes, and a move by 0 at depth 0 is no move")]
        // #[gamma::skip(literal.int_increment, reason = "a depth is a multiple of 8 bytes, and a move by 0 at depth 0 is no move")]
        if depth.0 != 0 {
            self.move_stack(-depth.0);
        }
        // invariant-not-enforced: stage-stays (specs/architecture/agenda.md): the stage is the code stack's words below
        // the context's base, as the block's access left them.
        // #[gamma::skip(arith.add_to_sub, reason = "RESUME_VALUE is 0")]
        // #[gamma::skip(call.replace_with_default, reason = "RESUME_VALUE is 0")]
        // #[gamma::skip(call_result.default, reason = "RESUME_VALUE is 0")]
        let value = self.context_at(self.layout.resume) + offset(RESUME_VALUE);
        x64!(self.asm ; mov eax, DWORD [rsp + value] ; jmp =>resume);
    }

    /// Writes the fault's path of an access at `label`: where it may end the run, first the test of the end's bit and
    /// its path ([`BlockOut::end_path`]); then the exit at `exit`, its depth dropped.
    fn write_fault(&mut self, label: ColdLabel, exit: FaultExit, end: Option<Ending>) {
        self.bind_cold(label);
        if let Some(ending) = end {
            let fault = self.asm.new_dynamic_label();
            x64!(self.asm ; bt rax, 33 ; jnc =>fault);
            self.end_path(exit, ending);
            x64!(self.asm ; =>fault);
        }
        self.at_base(|out| {
            out.give_back(exit.cycles);
            out.leave_at(exit.pc, ExitReason::Fault);
        });
    }

    /// Writes the cold path `cold` at its label's depth: an exit's at depth 0, a fault's after it drops its depth.
    fn write_cold(&mut self, cold: Cold) {
        let (pc, patch) = (self.layout.pc, self.layout.patch);
        match cold {
            Cold::Partial(label, at) => {
                self.bind_cold(label);
                let after = self.asm.new_dynamic_label();
                // invariant-not-enforced: nop-exit (crates/sim-engine/src/arena.rs): the 5 bytes before `after` are the
                // NOP until the stepping version's patch.
                self.asm.extend(&NOP5);
                x64!(self.asm
                    ; =>after
                    ; lea rax, [=>after]
                    ; mov QWORD [rsp + patch], rax
                );
                self.give_back(0);
                self.leave_at(at, ExitReason::Partial);
            }
            Cold::Step(label, at, cycles) => {
                self.bind_cold(label);
                self.give_back(cycles);
                self.leave_at(at, ExitReason::Step);
            }
            Cold::Unchained(label, at, after) => {
                self.bind_cold(label);
                x64!(self.asm
                    ; mov DWORD [rsp + pc], at.cast_signed()
                    ; lea rax, [=>after]
                    ; mov QWORD [rsp + patch], rax
                );
                self.leave(ExitReason::Unchained);
            }
            Cold::Miss(label) => {
                self.bind_cold(label);
                x64!(self.asm ; mov DWORD [rsp + pc], eax);
                self.leave(ExitReason::Miss);
            }
            Cold::Fault(label, exit, end) => self.write_fault(label, exit, end),
            Cold::Entry(depth, resume) => self.write_entry(depth, resume),
            Cold::ResumeTail(tail) => {
                x64!(self.asm ; =>tail);
                self.leave(ExitReason::Resume);
            }
            Cold::Changed(label, exit, boundary) => {
                // Never runs: the displacement of this jump to the boundary, just before the exit, names the boundary to
                // the access that patches it.
                x64!(self.asm ; jmp =>boundary);
                self.bind_cold(label);
                self.at_base(|out| {
                    let word = out.layout.word;
                    x64!(out.asm ; mov DWORD [rsp + word], exit.word.cast_signed());
                    out.give_back(exit.cycles);
                    out.leave_at(exit.pc, ExitReason::CodeChanged);
                });
            }
        }
    }

    /// The block's code, its exits written after it: its bytes, which the iterator takes out of the block, leaving it
    /// ready for the next one, at depth 0.
    ///
    /// # Errors
    /// The assembler's error of a label that doesn't resolve; [`BlockOut::clear`] then makes the block ready.
    pub fn finish(&mut self) -> Result<impl ExactSizeIterator<Item = u8> + '_, DynasmError> {
        // A path may add the block's tail, written after it.
        let mut k = 0;
        while let Some(&cold) = self.cold.get(k) {
            self.write_cold(cold);
            k += 1;
        }
        self.cold.clear();
        // #[gamma::skip(stmt.delete_assign, reason = "clear() resets it again")]
        self.tail = None;
        self.depth = Depth(0);
        self.asm.drain().map(Bytes)
    }
}

/// What only the output of `x86!` and an architecture's emitters use: where they write, and the encoder of the shortest
/// forms on registers known only at translation time ([`enc`]).
#[doc(hidden)]
pub mod __private {
    pub use super::Assembler;
    pub use crate::exec::enc;

    /// Where `x86!` writes an instruction that leaves the host flags alone.
    pub trait Assemble {
        /// The assembler.
        fn assembler(&mut self) -> &mut Assembler;
    }

    /// A block's assembler itself, outside any scope of an architecture.
    impl Assemble for Assembler {
        fn assembler(&mut self) -> &mut Assembler {
            self
        }
    }

    /// Where `x86!` and the encoder ([`enc`]) may write an instruction that changes the host flags: only a scope of the
    /// architecture that may write them, its flag setter's or its flag-clobbering one.
    #[diagnostic::on_unimplemented(
        message = "`x86!` and the encoder write an instruction that changes the host flags only inside `set_flags` or `clobbers_flags`",
        label = "not the scope of a flag setter or of the flag-clobbering scope"
    )]
    pub trait AssembleFlags: Assemble {
        /// The assembler.
        fn flags_assembler(&mut self) -> &mut Assembler {
            self.assembler()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(reg: HostReg) -> MapReg {
        MapReg::new(reg).expect("a register the map holds")
    }

    fn layout() -> Layout {
        Layout {
            limits: None,
            pc: 8,
            reason: 12,
            patch: 16,
            table: 64,
            table_mask: 0xFF,
            exit: 0x8000,
            access: AccessTable::new([
                0x9000, 0x9100, 0x9200, 0x9300, 0x9400, 0x9500, 0x9600, 0x9700, 0x9800, 0x9900,
            ]),
            changed_exit: 24,
            reads_change: false,
            ends_runs: false,
            word: 28,
            resume: 32,
            saved: vec![map(HostReg::Rsi)],
            map: Vec::new(),
            routines: None,
            fp: FpForm::Fma,
        }
    }

    fn count(code: &[u8], needle: &[u8]) -> usize {
        code.windows(needle.len()).filter(|w| *w == needle).count()
    }

    /// An access passes its instruction's exit of a change of code at the context's offset past the depth: `lea rcx,
    /// [rip + exit]` (48 8D 0D) and `mov [rsp + 64 + 24], rcx` (48 89 8C 24 58, 32 bits) in a stage; one with none 0, `mov QWORD
    /// [rsp + 24], 0` (48 C7 84 24 18 and 32 bits each). The exit follows a `jmp` (E9) to the boundary, which writes no
    /// code.
    #[test]
    fn an_access_passes_its_exit_which_follows_a_jump_to_its_boundary() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        let boundary = usize::try_from(out.offset()).expect("an offset fits a usize");
        let exit = out.changed_exit(0x102, 1, 7);
        assert_eq!(usize::try_from(out.offset()), Ok(boundary));
        let fault = FaultExit {
            pc: 0x100,
            cycles: 0,
        };
        let stage = out.stage();
        let store = AccessForm::new(Width::W32, Direction::Write, Align::Any);
        out.access_then(store, fault, Some(exit));
        out.unstage(stage);
        let load = AccessForm::new(Width::W32, Direction::Read, Align::Any);
        out.access_then(load, fault, None);
        let code: Vec<u8> = out
            .finish()
            .expect("the block of two accesses finishes")
            .collect();
        let none = [0x48, 0xC7, 0x84, 0x24, 0x18, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(count(&code, &none), 1, "{code:02x?}");
        let lea = code
            .windows(3)
            .position(|w| w == [0x48, 0x8D, 0x0D])
            .expect("the store passes its exit");
        assert_eq!(
            code[lea + 7..lea + 15],
            [0x48, 0x89, 0x8C, 0x24, 0x58, 0, 0, 0]
        );
        let displacement = |at: usize| {
            let bytes = code[at..at + 4].try_into().expect("four bytes");
            usize::try_from(i32::from_le_bytes(bytes)).ok()
        };
        let target = lea + 7 + displacement(lea + 3).expect("the exit lies after the access");
        let back = i32::from_le_bytes(code[target - 4..target].try_into().expect("four bytes"));
        assert_eq!(code[target - 5], 0xE9, "{code:02x?}");
        assert_eq!(target.checked_add_signed(back as isize), Some(boundary));
    }

    /// An indirect exit and a raise exit to a target outside eax move it there first, `mov eax, ecx` (89 c8); one
    /// in eax stays.
    #[test]
    fn an_indirect_target_moves_into_eax() {
        let mut out = BlockOut::new(layout());
        out.exit_indirect(HostReg::Rcx, 1);
        out.exit_raise(Raise::Target(HostReg::Rcx), 1);
        out.exit_indirect(HostReg::Rax, 1);
        let code = out
            .finish()
            .map(Iterator::collect::<Vec<u8>>)
            .unwrap_or_default();
        assert_eq!(count(&code, &[0x89, 0xC8]), 2, "{code:02x?}");
    }

    /// An unchained exit is its give-back, the patch site, the 5-byte NOP `0F 1F 44 00 00` (Intel SDM vol. 2B, NOP), then
    /// `jmp rel32` (E9) to its cold code, whose `lea rax, [rip + disp32]` (48 8D 05) leaves the address past the NOP.
    #[test]
    fn an_unchained_exit_is_a_nop_then_a_jump_to_its_cold_code() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        out.exit_direct(0x200, 9);
        let code: Vec<u8> = out
            .finish()
            .expect("the block of one direct exit finishes")
            .collect();
        let site = code
            .windows(4)
            .position(|w| w == give_back(1))
            .expect("the exit gives back a cycle")
            + 4;
        let after = site + 5;
        assert_eq!(
            code[site..after],
            [0x0F, 0x1F, 0x44, 0x00, 0x00],
            "{code:02x?}"
        );
        assert_eq!(code[after], 0xE9, "{code:02x?}");
        let rel = |at: usize| {
            let bytes = code[at..at + 4].try_into().expect("four bytes");
            isize::try_from(i32::from_le_bytes(bytes)).expect("an i32 fits an isize")
        };
        let cold = (after + 5)
            .checked_add_signed(rel(after + 1))
            .expect("the cold code lies in the block");
        let lea = cold
            + code[cold..]
                .windows(3)
                .position(|w| w == [0x48, 0x8D, 0x05])
                .expect("the cold code leaves the address past the NOP");
        assert_eq!((lea + 7).checked_add_signed(rel(lea + 3)), Some(after));
    }

    /// `add r15, cycles`: the give-back of an exit: REX.W and B 49, `add r/m64, imm8` 83 /0 ib or, where the cycles
    /// don't fit, `imm32` 81 /0 id, `ModRM` C7 (mod 3, reg 0, rm 7) (Intel SDM vol. 2, ADD, table 2-2).
    fn give_back(cycles: i32) -> Vec<u8> {
        match i8::try_from(cycles) {
            Ok(short) => vec![0x49, 0x83, 0xC7, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0xC7][..], &cycles.to_le_bytes()].concat(),
        }
    }

    /// Each exit gives back what it costs less than the max, a fault the max less the cycles before it, a partial exit
    /// all of it; an exit that costs the max gives nothing back.
    #[test]
    fn an_exit_gives_back_what_it_costs_less_than_the_max() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(1000));
        out.exit_direct(0x200, 1000);
        out.exit_direct(0x200, 999);
        out.exit_indirect(HostReg::Rax, 998);
        out.exit_raise(Raise::Exception(0x100), 997);
        let fault = FaultExit {
            pc: 0x100,
            cycles: 996,
        };
        out.read(Width::W32, Align::Natural, fault);
        let code: Vec<u8> = out
            .finish()
            .expect("the block with a raise and a read finishes")
            .collect();
        for back in [1, 2, 3, 4, 1000] {
            assert_eq!(count(&code, &give_back(back)), 1, "{back}: {code:02x?}");
        }
        // The first bytes of any give-back, of 8 bits and of 32.
        let short = count(&code, &give_back(1)[..3]);
        let long = count(&code, &give_back(1000)[..3]);
        assert_eq!((short, long), (4, 1), "{code:02x?}");
    }

    /// A block's start is its check of the budget, `sub r15, max; js`; the engine enters past it.
    #[test]
    fn a_block_starts_with_its_check_of_the_budget() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::MAX);
        let entry = out.offset();
        out.exit_direct(0x200, 1);
        let mut check = Assembler::new(0);
        let max = BlockCycles::MAX.get().cast_signed();
        x64!(check ; sub r15, max);
        let check = check.finalize().expect("the budget check assembles");
        let code: Vec<u8> = out
            .finish()
            .expect("the block with a direct exit finishes")
            .collect();
        assert_eq!(code[..check.len()], check[..]);
        assert_eq!(code[check.len()..check.len() + 2], [0x0F, 0x88]);
        assert_eq!(entry as usize, check.len() + 6);
    }

    /// The check's `js rel32` (0F 88) leads to the partial exit's cold code, which starts with its patch site, the 5-byte
    /// NOP `0F 1F 44 00 00`, and whose `lea rax, [rip + disp32]` (48 8D 05) leaves the address past the NOP.
    #[test]
    fn a_partial_exit_starts_with_a_nop_which_the_check_s_jump_leads_to() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        let entry = usize::try_from(out.offset()).expect("an offset fits a usize");
        out.exit_direct(0x200, 10);
        let code: Vec<u8> = out
            .finish()
            .expect("the block of one direct exit finishes")
            .collect();
        assert_eq!(code[entry - 6..entry - 4], [0x0F, 0x88], "{code:02x?}");
        let rel = |at: usize| {
            let bytes = code[at..at + 4].try_into().expect("four bytes");
            isize::try_from(i32::from_le_bytes(bytes)).expect("an i32 fits an isize")
        };
        let site = entry
            .checked_add_signed(rel(entry - 4))
            .expect("the partial exit lies in the block");
        let after = site + 5;
        assert_eq!(
            code[site..after],
            [0x0F, 0x1F, 0x44, 0x00, 0x00],
            "{code:02x?}"
        );
        assert_eq!(code[after..after + 3], [0x48, 0x8D, 0x05], "{code:02x?}");
        assert_eq!((after + 7).checked_add_signed(rel(after + 3)), Some(after));
    }

    /// The changes of the budget in r15: `sub r/m64, imm8` is REX.W 83 /5 ib and `add` 83 /0 ib, with `imm32` 81 /5 id
    /// and 81 /0 id (Intel SDM vol. 2, SUB, ADD); r15 is `ModRM` of mod 3 and rm 7, with REX.B (vol. 2, table 2-2): EF for
    /// digit 5, C7 for digit 0, REX 49.
    #[test]
    fn a_change_of_the_budget_that_fits_takes_8_bits() {
        for (max, back, sub, add) in [
            (
                127,
                1,
                &[0x49, 0x83, 0xEF, 127][..],
                &[0x49, 0x83, 0xC7, 1][..],
            ),
            (
                128,
                127,
                &[0x49, 0x81, 0xEF, 128, 0, 0, 0],
                &[0x49, 0x83, 0xC7, 127],
            ),
            (
                0x0001_0000,
                128,
                &[0x49, 0x81, 0xEF, 0, 0, 1, 0],
                &[0x49, 0x81, 0xC7, 128, 0, 0, 0],
            ),
        ] {
            let mut out = BlockOut::new(layout());
            out.begin(0x100, BlockCycles::new(max));
            let entry = out.offset();
            out.exit_direct(0x200, max - back);
            let entry = usize::try_from(entry).expect("an offset fits a usize");
            let code: Vec<u8> = out
                .finish()
                .expect("the block with its give-back finishes")
                .collect();
            assert_eq!(code[..sub.len()], *sub, "{max}");
            assert_eq!(code[entry..entry + add.len()], *add, "{back}");
        }
    }

    #[test]
    fn a_cleared_block_forgets_its_boundaries_and_its_max() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        let code = out.offset();
        out.step(0x102, 5, 7);
        let boundary = Boundary {
            code,
            cycles: BlockCycles::new(5),
            pc: 0x102,
            word: 7,
        };
        assert_eq!((out.max().get(), out.boundaries()), (10, &[boundary][..]));
        out.clear();
        assert_eq!(out.max(), BlockCycles::MAX);
        assert_eq!((out.offset(), out.boundaries()), (0, &[][..]));
    }

    #[test]
    fn the_cycles_of_a_block_saturate_at_the_largest_immediate() {
        let largest = (1 << 23) - 1;
        for (cycles, kept) in [
            (0, 0),
            (largest - 1, largest - 1),
            (largest, largest),
            (largest + 1, largest),
            (u32::MAX, largest),
        ] {
            assert_eq!(u32::from(BlockCycles::new(cycles)), kept);
        }
    }

    /// Each exit reason's word names it; the word after the last names none.
    #[test]
    fn an_exit_reason_word_names_its_reason() {
        for reason in [
            ExitReason::Step,
            ExitReason::Unchained,
            ExitReason::Miss,
            ExitReason::Lookup,
            ExitReason::Fault,
            ExitReason::Partial,
            ExitReason::CodeChanged,
            ExitReason::State,
            ExitReason::Ended,
            ExitReason::Resume,
        ] {
            assert_eq!(ExitReason::try_from(reason as u32), Ok(reason));
        }
        assert_eq!(ExitReason::try_from(10), Err(InvalidExitReason(10)));
    }

    /// The map holds no scratch register, neither rsp nor the context's and the state's registers.
    #[test]
    fn a_map_register_is_none_of_the_engines() {
        for reg in [
            HostReg::Rax,
            HostReg::Rcx,
            HostReg::Rdx,
            HostReg::Rsp,
            HostReg::R14,
            HostReg::R15,
        ] {
            assert_eq!(MapReg::new(reg), None, "{reg:?}");
        }
        assert_eq!(
            MapReg::new(HostReg::Rbx).map(MapReg::host),
            Some(HostReg::Rbx)
        );
    }

    /// A call of the engine's access keeps the stack aligned to 16: an odd number of saved registers adds 8 bytes,
    /// `lea rsp, [rsp - 8]` (48 8d 64 24 f8); an even number none.
    #[test]
    fn a_call_of_the_access_keeps_the_stack_aligned() {
        let pad = [0x48, 0x8D, 0x64, 0x24, 0xF8];
        let fault = FaultExit { pc: 0, cycles: 0 };
        for (saved, pads) in [
            (vec![map(HostReg::Rsi)], 1),
            (vec![map(HostReg::Rsi), map(HostReg::Rdi)], 0),
        ] {
            let mut out = BlockOut::new(Layout { saved, ..layout() });
            out.read(Width::W32, Align::Natural, fault);
            let code = out
                .finish()
                .map(Iterator::collect::<Vec<u8>>)
                .unwrap_or_default();
            assert_eq!(count(&code, &pad), pads, "{code:02x?}");
        }
    }

    /// The bytes `write` assembles.
    fn x64(write: impl FnOnce(&mut Assembler)) -> Vec<u8> {
        let mut asm = Assembler::new(0);
        write(&mut asm);
        asm.finalize().expect("the instructions assemble")
    }

    /// `lea rsp, [rsp + bytes]`.
    fn move_rsp(bytes: i8) -> Vec<u8> {
        x64(|a| x64!(a ; lea rsp, [BYTE rsp + bytes]))
    }

    /// The context each access of `code` passes in rdi, in order, as its offset from the stack pointer: `at` of
    /// `lea rdi, [rsp + at]` (48 8D 7C 24 and 8 bits, or 48 8D BC 24 and 32).
    fn contexts(code: &[u8]) -> Vec<i32> {
        let mut found = Vec::new();
        let mut at = 0;
        while at < code.len() {
            let (context, len) = match code[at..] {
                [0x48, 0x8D, 0x7C, 0x24, short, ..] => (Some(i32::from(short.cast_signed())), 5),
                [0x48, 0x8D, 0xBC, 0x24, a, b, c, d, ..] => {
                    (Some(i32::from_le_bytes([a, b, c, d])), 8)
                }
                _ => (None, 1),
            };
            found.extend(context);
            at += len;
        }
        found
    }

    /// An access of a word, which shows the depth: with the layout's one saved register it passes the context at the
    /// depth plus 16, its push and the 8 bytes that align the stack.
    fn probe(out: &mut BlockOut) {
        out.read(Width::W32, Align::Any, FaultExit { pc: 0, cycles: 0 });
    }

    /// The bytes of `out`'s block.
    fn code(out: &mut BlockOut) -> Vec<u8> {
        out.finish().expect("the block finishes").collect()
    }

    /// A cold path is written at the depth of the code its label was made in, wherever it is written: an access in it
    /// passes the context past the stage it was made in, or at its offset outside one.
    #[test]
    fn a_cold_path_is_written_at_the_depth_its_label_was_made_at() {
        let mut out = BlockOut::new(layout());
        let stage = out.stage();
        let inside = out.cold_label();
        out.unstage(stage);
        let outside = out.cold_label();
        out.bind_cold(outside);
        probe(&mut out);
        out.bind_cold(inside);
        probe(&mut out);
        // A stage opened in a cold path made inside one is a second stage below it.
        let stage = out.stage();
        probe(&mut out);
        out.unstage(stage);
        probe(&mut out);
        assert_eq!(contexts(&code(&mut out)), [16, 80, 144, 80]);
    }

    /// A slow call inside a stage drops the stage at its fault, before the give-back and the exit, and none outside
    /// one; the context it passes in rdi is the stack pointer plus the depth and its pushes: `mov rdi, rsp` at none,
    /// else `lea rdi, [rsp + depth]`, 8 bits up to 127, else 32.
    #[test]
    fn a_slow_call_passes_the_context_past_its_pushes_and_its_fault_drops_the_stage() {
        let fault = FaultExit { pc: 0, cycles: 0 };
        let rdi = |at: i32| match i8::try_from(at) {
            Ok(0) => x64(|a| x64!(a ; mov rdi, rsp)),
            Ok(short) => x64(|a| x64!(a ; lea rdi, [BYTE rsp + short])),
            Err(_) => x64(|a| x64!(a ; lea rdi, [rsp + at])),
        };
        let eight = [
            HostReg::Rbx,
            HostReg::Rbp,
            HostReg::Rsi,
            HostReg::Rdi,
            HostReg::R8,
            HostReg::R9,
            HostReg::R10,
            HostReg::R11,
        ];
        for (saved, staged, context, drops) in [
            (vec![], false, 0, 0),
            (vec![map(HostReg::Rsi)], false, 16, 0),
            (vec![map(HostReg::Rsi)], true, 80, 1),
            (eight.map(map).to_vec(), true, 128, 1),
        ] {
            let mut out = BlockOut::new(Layout { saved, ..layout() });
            let stage = out.stage();
            if !staged {
                out.unstage(stage);
            }
            out.read(Width::W32, Align::Natural, fault);
            let code = code(&mut out);
            assert_eq!(count(&code, &rdi(context)), 1, "{context}: {code:02x?}");
            // The stage's own end, if closed, and the fault's drop of it.
            let lifts = usize::from(!staged) + drops;
            assert_eq!(count(&code, &move_rsp(64)), lifts, "{context}: {code:02x?}");
            // The fault's exit stores its pc at the context's offset, after the drop.
            let pc = layout().pc;
            let store = x64(|a| x64!(a ; mov DWORD [rsp + pc], 0));
            let at = |part: &[u8]| code.windows(part.len()).rposition(|w| w == part);
            assert_eq!(count(&code, &store), 1, "{code:02x?}");
            assert!(drops == 0 || at(&move_rsp(64)) < at(&store), "{code:02x?}");
        }
    }

    /// An exit written inside a stage drops it first, `lea rsp, [rsp + 64]`, and reaches the context at its offsets;
    /// the code after it is still inside the stage.
    #[test]
    fn an_exit_inside_a_stage_drops_it() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        let stage = out.stage();
        out.exit_direct(0x200, 1);
        out.exit_indirect(HostReg::Rax, 2);
        out.exit_raise(Raise::Exception(0x300), 3);
        out.exit_raise(Raise::Target(HostReg::Rcx), 4);
        probe(&mut out);
        out.unstage(stage);
        let code = code(&mut out);
        // Four exits, the stage's end, and the probe's fault.
        assert_eq!(count(&code, &move_rsp(64)), 6, "{code:02x?}");
        // The access after the exits is still inside the stage.
        assert_eq!(contexts(&code), [80], "{code:02x?}");
        let (table, pc) = (layout().table, layout().pc);
        let indirect = x64(|a| x64!(a ; cmp DWORD [rsp + rcx + table], eax));
        let raise = x64(|a| x64!(a ; mov DWORD [rsp + pc], 0x300));
        // The raise to rcx's target and the indirect exit's miss.
        let target = x64(|a| x64!(a ; mov DWORD [rsp + pc], eax));
        for (exit, n) in [(indirect, 1), (raise, 1), (target, 2)] {
            assert_eq!(count(&code, &exit), n, "{exit:02x?}: {code:02x?}");
        }
        // Each drop is followed by the exit's give-back, `add r15, back`: 9, 8, 7, 6 of the max of 10.
        for back in [9_i8, 8, 7, 6] {
            let add = x64(|a| x64!(a ; add r15, BYTE back));
            let dropped = [move_rsp(64), add].concat();
            assert_eq!(count(&code, &dropped), 1, "{back}: {code:02x?}");
        }
    }

    /// An exit inside two stages drops both, 128 bytes, past an 8-bit displacement: `lea rsp, [rsp + 128]`.
    #[test]
    fn an_exit_inside_two_stages_drops_both() {
        let mut out = BlockOut::new(layout());
        let outer = out.stage();
        let inner = out.stage();
        out.exit_raise(Raise::State(0x100), 0);
        out.unstage(inner);
        out.unstage(outer);
        let code = code(&mut out);
        let both = x64(|a| x64!(a ; lea rsp, [rsp + 128]));
        assert_eq!(count(&code, &both), 1, "{code:02x?}");
        assert_eq!(count(&code, &move_rsp(64)), 2, "{code:02x?}");
    }

    /// A cleared block and a finished one start at depth 0, whatever stage was left open.
    #[test]
    fn a_cleared_or_finished_block_starts_at_the_context_s_base() {
        let mut out = BlockOut::new(layout());
        let _stage = out.stage();
        out.clear();
        probe(&mut out);
        assert_eq!(contexts(&code(&mut out)), [16]);
        let _stage = out.stage();
        let label = out.cold_label();
        out.bind_cold(label);
        let _finished = code(&mut out);
        probe(&mut out);
        assert_eq!(contexts(&code(&mut out)), [16]);
    }

    /// A block that jumps to a label it never defines doesn't finish.
    #[test]
    fn a_label_that_is_never_defined_fails_the_finish() {
        let mut out = BlockOut::new(layout());
        let label = out.asm().new_dynamic_label();
        dynasm!(out.asm() ; .arch x64 ; jmp =>label);
        assert!(out.finish().is_err());
    }

    /// A block cleared after a finish that failed, or with a jump to a label it never defines, writes the bytes of a
    /// fresh one; the finished bytes say their count.
    #[test]
    fn a_block_cleared_after_a_failed_finish_writes_the_bytes_of_a_fresh_one() {
        let write = |out: &mut BlockOut| {
            out.exit_indirect(HostReg::Rcx, 1);
            out.exit_direct(0x100, 2);
            let mut code = out.finish().expect("the block with two exits finishes");
            let len = code.len();
            let mut bytes = Vec::new();
            while let Some(byte) = code.next() {
                bytes.push(byte);
                assert_eq!(code.len(), len - bytes.len());
            }
            assert_eq!(bytes.len(), len);
            bytes
        };
        let mut out = BlockOut::new(layout());
        let label = out.asm().new_dynamic_label();
        dynasm!(out.asm() ; .arch x64 ; jmp =>label);
        out.exit_direct(0x200, 3);
        assert!(out.finish().is_err());
        out.clear();
        let reused = write(&mut out);
        let label = out.asm().new_dynamic_label();
        dynasm!(out.asm() ; .arch x64 ; jmp =>label);
        out.clear();
        assert_eq!(write(&mut out), reused);
        assert_eq!(write(&mut BlockOut::new(layout())), reused);
    }

    /// A read and a write each call the access with their word in edx, `mov edx, imm32` (ba); a write moves its value
    /// from edx into ecx first, `mov ecx, edx` (89 d1). Without a begun block the constant is the most cycles.
    #[test]
    fn a_read_and_a_write_pass_their_access_word() {
        let fault = FaultExit { pc: 0, cycles: 0 };
        let constant = BlockCycles::MAX.get();
        for width in [Width::W8, Width::W16, Width::W32] {
            let mut out = BlockOut::new(layout());
            out.read(width, Align::Natural, fault);
            out.write(width, Align::Any, fault);
            let code: Vec<u8> = out
                .finish()
                .expect("the block with a read and a write finishes")
                .collect();
            let word = [&[0xBA][..], &constant.to_le_bytes()].concat();
            assert_eq!(count(&code, &word), 2, "{code:02x?}");
            assert_eq!(count(&code, &[0x89, 0xD1]), 1, "{code:02x?}");
        }
    }

    const WIDTHS: [Width; 3] = [Width::W8, Width::W16, Width::W32];
    const DIRECTIONS: [Direction; 2] = [Direction::Read, Direction::Write];
    const ALIGNS: [Align; 2] = [Align::Any, Align::Natural];

    /// `ALL` holds each form once, at its place in a table.
    #[test]
    fn each_form_is_once_in_all_at_its_place() {
        let table = AccessTable::new(core::array::from_fn(|k| k));
        for (k, form) in AccessForm::ALL.into_iter().enumerate() {
            assert_eq!(table.address(form), k);
            let same = AccessForm::ALL.iter().filter(|&&f| f == form).count();
            assert_eq!(same, 1, "{form:?}");
        }
    }

    /// Every width, direction, and alignment is a form of `ALL`; a byte's two alignments are one form.
    #[test]
    fn each_access_has_a_form_and_a_byte_one_alignment() {
        for (width, direction) in WIDTHS.into_iter().flat_map(|w| DIRECTIONS.map(|d| (w, d))) {
            let [any, natural] = ALIGNS.map(|align| AccessForm::new(width, direction, align));
            assert!(AccessForm::ALL.contains(&any) && AccessForm::ALL.contains(&natural));
            assert_eq!(any == natural, width == Width::W8, "{width:?}");
            assert_eq!((any.width(), any.direction()), (width, direction));
            assert_eq!((natural.width(), natural.direction()), (width, direction));
            assert_eq!(any.align(), Align::Any);
        }
        let natural = AccessForm::new(Width::W16, Direction::Read, Align::Natural);
        assert_eq!(natural.align(), Align::Natural);
    }

    /// The call site of each form loads that form's address into rax, `mov rax, imm64` (48 b8), the others' not, and
    /// its word into edx, `mov edx, imm32` (ba), the constant alone: the most cycles less the 3 before the instruction,
    /// without a begun block.
    #[test]
    fn each_form_s_call_site_loads_its_address_and_the_constant() {
        let word = [&[0xBA][..], &(BlockCycles::MAX.get() - 3).to_le_bytes()].concat();
        let fault = FaultExit { pc: 0, cycles: 3 };
        for form in AccessForm::ALL {
            let mut out = BlockOut::new(layout());
            match form.direction() {
                Direction::Read => out.read(form.width(), form.align(), fault),
                Direction::Write => out.write(form.width(), form.align(), fault),
            }
            let code: Vec<u8> = out
                .finish()
                .expect("the block with one access finishes")
                .collect();
            assert_eq!(count(&code, &word), 1, "{form:?} {code:02x?}");
            for other in AccessForm::ALL {
                let address = layout().access.address(other) as u64;
                let load = [&[0x48, 0xB8][..], &address.to_le_bytes()].concat();
                let loads = usize::from(other == form);
                assert_eq!(count(&code, &load), loads, "{form:?} {other:?}");
            }
        }
    }

    /// The seam of the patch check holds the end of each instruction with an exit of a change of code, and only those:
    /// none before the first, one per exit after, each at its instruction's boundary.
    #[test]
    fn each_exit_of_a_change_of_code_gives_its_instruction_s_end() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        assert_eq!(out.changed_ends().count(), 0);
        let mut boundaries = Vec::new();
        for pc in [0x102, 0x104] {
            boundaries.push(out.offset());
            out.changed_exit(pc, 1, 7);
        }
        let ends: Vec<u32> = out
            .changed_ends()
            .collect::<Vec<_>>()
            .into_iter()
            .map(|end| {
                let offset = out
                    .asm()
                    .labels()
                    .resolve_dynamic(end)
                    .expect("an end's label is defined");
                u32::try_from(offset.0).expect("an offset fits a u32")
            })
            .collect();
        assert_eq!(ends, boundaries);
    }
}
