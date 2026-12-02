//! The translator's side of an ISA: [`Translate`] writes a block's x86-64 code into a [`BlockOut`], which holds the
//! assembler, writes the block's exits and its slow-path calls, and knows the context's layout
//! (specs/planned/handler-tier/translator.md). One `BlockOut` writes every block of a layout: its buffers are reserved
//! once and kept, so writing a block allocates nothing (specs/planned/vectors-and-speed/compile-buffers.md).
//!
//! ```text
//!  engine ──► BlockOut::new(layout) ──► clear ──► Translate::translate(code, key, out) ──► BlockOut::finish
//!                                         ▲         │ begin(), asm(), exit_*(), slow_*()    │ the code's bytes
//!                                         │         ▼                                       ▼
//!                                         └──── the next block ◄──────────────── the engine places them
//! ```
//!
//! The ABI of the code: [`BlockOut::CONTEXT`] holds the engine's context, [`BlockOut::STATE`] the core's state; rax,
//! rcx, and rdx are scratch; the ISA keeps guest state in the host registers of [`Translate::save_map`] across
//! blocks. Every exit leaves the state exact but for the registers of the map, which the engine's exit stub
//! stores.
//!
//! The budget (specs/planned/vectors-and-speed/early-exits.md): a block takes its max, the cycles of its most expensive
//! exit, off the budget at its start and goes on if what is left isn't negative; each exit gives back what it costs
//! less. Where the max doesn't fit, the block gives it back and leaves with [`ExitReason::Partial`], and the engine
//! stops the run inside the block, at the [`Boundary`] its deadline names.

use core::num::NonZeroUsize;

use dynasmrt::x64::X64Relocation;
use dynasmrt::{DynamicLabel, DynasmApi, DynasmError, DynasmLabelApi, VecAssembler, dynasm};

use crate::memory::{Access, Align, Code, Fault, Width};

/// The assembler a block is written with.
pub type Assembler = VecAssembler<X64Relocation>;

/// Where a block starts: the pc and the ISA's key word, whatever else its code depends on (Armv8-M: ITSTATE and
/// EPSR.T).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockKey {
    /// The address of the block's first instruction.
    pub pc: u32,
    /// The ISA's key word.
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

/// A host register an ISA may keep guest state in across blocks: any but the scratch registers (rax, rcx, rdx),
/// the stack pointer, [`BlockOut::STATE`], and [`BlockOut::CONTEXT`].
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

/// An ISA the translator runs: it writes the code of a block into a [`BlockOut`].
///
/// # Safety
/// The engine runs the code an implementation writes as it is. The code keeps the ABI of [`BlockOut`]: it leaves
/// [`BlockOut::CONTEXT`], [`BlockOut::STATE`], and the callee-saved registers outside [`Translate::save_map`] as it
/// found them, and the stack pointer as it found it at every exit, call, and access; it reads and writes memory only
/// within `size_of::<State>()` of [`BlockOut::STATE`], within the regions of the layout through their host addresses in
/// the context, and through [`BlockOut::slow_load`] and [`BlockOut::slow_store`]; and it leaves the block only
/// through the exits of [`BlockOut`]. Every label it jumps to is defined in the block. The engine overwrites the 5
/// bytes at a [`Boundary`]'s code by a jump to its stop routine, and enters a block at its start or past its check, at
/// [`BlockOut::entry`]: nothing jumps into those bytes past the first, they lie in the block's code, and at a boundary the
/// stack pointer is as the block found it, the scratch registers and the xmm registers hold no value, and the state's
/// bytes and the host flags are as [`Translate::stopped`] reads them. It also enters a block at a boundary, with the state
/// and the host flags as [`Translate::resumed`] leaves them, the status flags alone ([`HostFlags`]: no other bit of the
/// flags register changes), for which the same holds. [`Translate::translate_first`] keeps
/// the same rules.
#[expect(
    unsafe_code,
    reason = "the engine runs the code an ISA writes: the trait states what that code upholds (coding-guidelines.md, \"unsafe\")"
)]
pub unsafe trait Translate {
    /// The core's state, which the code reads and writes in place.
    type State: Copy + core::fmt::Debug;

    /// Sets the pc of `state`: the engine's, after each exit.
    fn set_pc(state: &mut Self::State, pc: u32);

    /// Writes the code of the block that starts at `entry` into `out`, its instructions fetched from `code`.
    ///
    /// # Errors
    /// The [`Fault`] of the fetch of the block's first instruction.
    fn translate(&self, code: &impl Code, entry: BlockKey, out: &mut BlockOut)
    -> Result<(), Fault>;

    /// Writes the code of the first `count` instructions of the block that starts at `entry` into `out`, as a block of
    /// their own; of the whole block, if it has no more.
    ///
    /// # Errors
    /// As [`Translate::translate`].
    fn translate_first(
        &self,
        code: &impl Code,
        entry: BlockKey,
        count: NonZeroUsize,
        out: &mut BlockOut,
    ) -> Result<(), Fault>;

    /// Completes `state` where a run stopped at a boundary inside a block: from the boundary's `word`, which the ISA gave
    /// [`BlockOut::boundary`], and the host flags the code held there. The engine sets the pc, and the registers of the
    /// map are in the state already.
    fn stopped(state: &mut Self::State, word: u32, flags: HostFlags);

    /// Makes `state` the one the code holds at a boundary of the word `word`, whose pc is the state's, and gives the host
    /// flags the code goes on from there with; none if the code goes on as if the state were another: `state` is then any.
    fn resumed(state: &mut Self::State, word: u32) -> Option<HostFlags>;

    /// The keys of the blocks that may hold the instruction at the pc of `state` after their first one, the nearest first.
    fn earlier_keys(&self, state: &Self::State) -> impl Iterator<Item = BlockKey>;

    /// The key of the block that starts at `state`: a run's start, an indirect miss.
    fn key(&self, state: &Self::State) -> BlockKey;

    /// The host registers that hold guest state across blocks: the engine's entry stub fills them from the state
    /// fields of [`Translate::load_map`], its exit stub stores them, and a slow-path call keeps them.
    fn save_map(&self) -> &'static [MapReg];

    /// The byte offset in the state of each register of [`Translate::save_map`], in its order.
    fn load_map(&self) -> &'static [usize];
}

/// Why a block's code returned to the engine, the word it leaves in the context.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum ExitReason {
    /// The stop routine, to which the engine patched a jump in at an instruction boundary inside a block, with the host
    /// flags in the context.
    Stop,
    /// A direct exit not yet chained: the engine finds the block of the state and patches the jump.
    Unchained,
    /// An indirect exit whose pc the table doesn't hold: the engine finds the block of the state and fills the table.
    Miss,
    /// A branch the table can't take (Armv8-M: to EPSR.T 0): the engine goes on with the block of the state.
    Lookup,
    /// A raise: the ISA wrote it into the state; the run ends at the pc.
    Raise,
    /// A memory access faulted: the run ends at the pc with the fault in the context.
    Fault,
    /// A breakpoint instruction: the run ends at the pc with [`RunEnd::Breakpoint`](crate::RunEnd).
    Breakpoint,
    /// A block's max doesn't fit the budget: nothing of it ran, and the engine stops inside it at the deadline, or runs
    /// it without its check.
    Partial,
}

/// A word that names no [`ExitReason`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0} names no exit reason")]
pub struct InvalidExitReason(pub u32);

impl TryFrom<u32> for ExitReason {
    type Error = InvalidExitReason;

    fn try_from(word: u32) -> Result<Self, InvalidExitReason> {
        [
            Self::Stop,
            Self::Unchained,
            Self::Miss,
            Self::Lookup,
            Self::Raise,
            Self::Fault,
            Self::Breakpoint,
            Self::Partial,
        ]
        .into_iter()
        .find(|&reason| reason as u32 == word)
        .ok_or(InvalidExitReason(word))
    }
}

/// How a raise exit ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Raise {
    /// The instruction at the address raised an exception, which the ISA wrote into the state.
    Exception(u32),
    /// A branch to the address in the register that the indirect table can't take: the engine goes on with the
    /// block of the state there, which raises (Armv8-M: INVSTATE).
    Target(HostReg),
    /// The breakpoint instruction at the address: the run ends with [`RunEnd::Breakpoint`](crate::RunEnd).
    Breakpoint(u32),
}

/// Where a faulting access stops the run: the instruction's address and the block's cycles before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FaultExit {
    /// The address of the instruction.
    pub pc: u32,
    /// The cycles of the block before the instruction.
    pub cycles: u32,
}

/// Cycles of a block: at most `i32::MAX`, since the code takes them off the budget and gives them back by a
/// sign-extended 32-bit immediate. More saturate there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockCycles(u32);

impl BlockCycles {
    /// The most cycles there are.
    pub const MAX: Self = Self(i32::MAX.cast_unsigned());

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

/// An instruction boundary inside a block, where the engine stops a run whose deadline falls there.
///
/// It writes a jump of 5 bytes to its stop routine over the code; a run may also go on there
/// (specs/planned/vectors-and-speed/early-exits.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Boundary {
    /// The offset in the block's code where the jump goes.
    pub code: u32,
    /// The block's cycles before the boundary.
    pub cycles: BlockCycles,
    /// The address of the instruction after the boundary.
    pub pc: u32,
    /// What [`Translate::stopped`] completes the state from, and [`Translate::resumed`] prepares it from.
    pub word: u32,
    /// The instructions since the last boundary whose state the code holds: 0 at such a boundary.
    pub span: u32,
}

/// The host's status flags: a flags register with no other bit set but bit 1, which reads as 1 (Intel SDM vol. 1 §3.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HostFlags(u64);

/// Every flag clear.
impl Default for HostFlags {
    fn default() -> Self {
        Self::new(0)
    }
}

impl HostFlags {
    /// CF, PF, AF, ZF, SF, and OF.
    const STATUS: u64 = 0x8D5;

    /// The status flags of the flags register `bits`, as `pushfq` gives it.
    #[must_use]
    pub const fn new(bits: u64) -> Self {
        Self(bits & Self::STATUS | 2)
    }

    /// The flags CF, ZF, SF, and OF, the others clear.
    #[must_use]
    pub fn of([carry, zero, sign, overflow]: [bool; 4]) -> Self {
        let bits = [(carry, 0), (zero, 6), (sign, 7), (overflow, 11)];
        Self::new(
            bits.into_iter()
                .fold(0, |flags, (flag, at)| flags | u64::from(flag) << at),
        )
    }

    /// The flags register.
    #[must_use]
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// CF.
    #[must_use]
    pub const fn carry(self) -> bool {
        self.0 & 1 != 0
    }

    /// ZF.
    #[must_use]
    pub const fn zero(self) -> bool {
        self.0 >> 6 & 1 != 0
    }

    /// SF.
    #[must_use]
    pub const fn sign(self) -> bool {
        self.0 >> 7 & 1 != 0
    }

    /// OF.
    #[must_use]
    pub const fn overflow(self) -> bool {
        self.0 >> 11 & 1 != 0
    }
}

/// A region of the address space as the code is compiled for it: its guest range and access, and where the context
/// holds its host address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RegionLayout {
    /// The guest address of the region's first byte.
    pub base: u32,
    /// The number of bytes.
    pub len: u32,
    /// What the region allows.
    pub access: Access,
    /// The offset in the context of the region's host address, a `u64`.
    pub host: i8,
}

/// The engine's layout of the context and the addresses a block's code reaches, as the engine gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The offset of the budget, an `i64`: the cycles left before the deadline, less one, and less the max of the block
    /// that runs.
    pub budget: i8,
    /// The offset of the `u32` pc an exit leaves.
    pub pc: i32,
    /// The offset of the `u32` [`ExitReason`].
    pub reason: i32,
    /// The offset of the `u64` address an unchained exit leaves: just past its jump, whose 32-bit displacement
    /// the engine patches; a partial exit leaves the address of its block.
    pub patch: i32,
    /// The offset of the indirect table: entries of 16 bytes, a `u32` pc and the `u64` address of its block at 8.
    pub table: i32,
    /// The number of entries of the indirect table, less one: a power of two less one.
    pub table_mask: u32,
    /// The address of the exit stub.
    pub exit: usize,
    /// The address of the slow-path load, `extern "C" fn(context, address, access) -> u64`.
    pub slow_load: usize,
    /// The address of the slow-path store, `extern "C" fn(context, address, access, value) -> u64`.
    pub slow_store: usize,
    /// The host registers of the map that a call doesn't keep, which the slow path saves.
    pub saved: Vec<MapReg>,
    /// The regions the code is compiled for.
    pub regions: Vec<RegionLayout>,
}

/// The code bytes a [`BlockOut`] reserves: more than a block of the largest size an ISA writes, the Armv8-M cap of 48
/// of its longest emitter (the engine's arena test bounds it at 128 KiB).
const CODE_BYTES: usize = 128 << 10;

/// The dynamic labels, the relocations, and the exits a [`BlockOut`] reserves: about three times what a block of the
/// largest size writes (48 `STMDB` of 14 registers, each access three labels and four jumps: under 3 000), which the
/// engine's compile test checks.
const LABELS: usize = 8 << 10;

/// The local labels, and the references to them, a [`BlockOut`] reserves: 8 of each an instruction of a block of the
/// largest size. The ISA's allocation test checks that 48 of any one instruction, from samples of every encoding, fit:
/// 5 labels and 6 references an instruction are the least that pass it. The labels are in a map by their name and their
/// number among those of the name, which the block's end empties.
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

/// The bit of a slow-path call's result that says the access faulted; the value is in the low 32 bits.
pub const SLOW_FAULT: u64 = 1 << 32;

/// The access word of a slow-path call: the width's bytes in bits 7:0, and bit 8 for natural alignment.
#[must_use]
const fn slow_access(width: Width, align: Align) -> u32 {
    width.bytes() | (matches!(align, Align::Natural) as u32) << 8
}

/// The code of a path to the exit the block writes after its hot code.
#[derive(Clone, Copy, Debug)]
enum Cold {
    /// The max given back and a partial exit at the pc, of the block that starts at the second label.
    Partial(DynamicLabel, u32, DynamicLabel),
    /// An unchained exit to the pc, its jump's displacement just before the second label.
    Unchained(DynamicLabel, u32, DynamicLabel),
    /// A miss of the indirect table, the pc in eax.
    Miss(DynamicLabel),
    /// A fault of a slow-path call.
    Fault(DynamicLabel, FaultExit),
}

/// A change of the budget, by the digit of x86's opcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Change {
    Add = 0,
    Sub = 5,
}

/// The code of one block as the ISA writes it: the assembler, the exits, the slow-path calls, and the layout of the
/// context.
#[derive(Debug)]
pub struct BlockOut {
    asm: Assembler,
    layout: Layout,
    cold: Vec<Cold>,
    /// The cycles of the block's most expensive exit.
    max: BlockCycles,
    /// The offset past the check of the budget.
    entry: u32,
    boundaries: Vec<Boundary>,
}

/// `dynasm!` for x86-64 into `$asm`.
macro_rules! x64 {
    ($asm:expr; $($t:tt)*) => {
        dynasm!($asm ; .arch x64 ; $($t)*)
    };
}

impl BlockOut {
    /// The register that holds the engine's context.
    pub const CONTEXT: HostReg = HostReg::R15;

    /// The register that holds the address of the state.
    pub const STATE: HostReg = HostReg::R14;

    /// The blocks written with the engine's `layout`, their buffers reserved for a block of the largest size an ISA
    /// writes. Block code uses only relative relocations: it runs at any address.
    #[must_use]
    pub fn new(layout: Layout) -> Self {
        Self {
            asm: Assembler::new_with_capacity(0, CODE_BYTES, LOCALS, 0, LABELS, LOCALS, LABELS),
            layout,
            cold: Vec::with_capacity(LABELS),
            max: BlockCycles::MAX,
            entry: 0,
            boundaries: Vec::with_capacity(LABELS),
        }
    }

    /// Makes the block ready for the next one: forgets the code, the labels, the relocations, and the exits written
    /// since the last [`BlockOut::finish`], or since an error of it, and keeps their buffers.
    pub fn clear(&mut self) {
        self.cold.clear();
        self.boundaries.clear();
        self.max = BlockCycles::MAX;
        self.entry = 0;
        // Each failed drain drops what failed it: the error the assembler held, the static relocations, or the dynamic
        // ones, in that order; the fourth drain succeeds at the latest.
        while self.asm.drain().is_err() {}
    }

    /// The assembler.
    pub const fn asm(&mut self) -> &mut Assembler {
        &mut self.asm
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

    /// The offset in the block's code past its check of the budget.
    #[must_use]
    pub const fn entry(&self) -> u32 {
        self.entry
    }

    /// The boundaries inside the block, in the order of their cycles.
    #[must_use]
    pub fn boundaries(&self) -> &[Boundary] {
        &self.boundaries
    }

    /// The regions the code is compiled for.
    #[must_use]
    pub fn regions(&self) -> &[RegionLayout] {
        &self.layout.regions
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
        let (start, partial) = (self.asm.new_dynamic_label(), self.asm.new_dynamic_label());
        x64!(self.asm ; =>start);
        self.change_budget(Change::Sub, max);
        x64!(self.asm ; js =>partial);
        self.entry = self.offset();
        self.cold.push(Cold::Partial(partial, pc, start));
    }

    /// Gives back what `cycles` of the block cost less than its max. Clobbers the host flags.
    fn give_back(&mut self, cycles: u32) {
        let spent = BlockCycles::new(cycles).get();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: exit-within-max (no exit of a block costs more than its max)"
        )]
        let back = self
            .max
            .get()
            .checked_sub(spent)
            .expect("an exit costs at most the block's max");
        if back > 0 {
            self.change_budget(Change::Add, BlockCycles::new(back));
        }
    }

    /// `cycles` added to the budget or taken off it, as 8 bits if they fit: dynasm writes 32 bits for an immediate known
    /// only at run time.
    fn change_budget(&mut self, change: Change, cycles: BlockCycles) {
        let (budget, cycles) = (self.layout.budget, cycles.get().cast_signed());
        match (i8::try_from(cycles), change) {
            (Ok(short), change) => {
                // `add r/m64, imm8` is REX.W 83 /0 ib, `sub` /5; REX.B and rm 7 are r15, mod 1 an 8-bit displacement (Intel
                // SDM vol. 2, ADD, SUB, §2.1.5).
                let modrm = 0x47 | (change as u8) << 3;
                let bytes = [budget, short].map(i8::cast_unsigned);
                x64!(self.asm ; .bytes [0x49_u8, 0x83, modrm] ; .bytes bytes);
            }
            (Err(_), Change::Add) => x64!(self.asm ; add QWORD [BYTE r15 + budget], cycles),
            (Err(_), Change::Sub) => x64!(self.asm ; sub QWORD [BYTE r15 + budget], cycles),
        }
    }

    /// Marks the boundary in front of the code written next, of the instruction at `pc`, after `cycles` of the block;
    /// `word` and `span` as [`Boundary`]'s.
    pub fn boundary(&mut self, pc: u32, cycles: u32, word: u32, span: u32) {
        let (code, cycles) = (self.offset(), BlockCycles::new(cycles));
        self.boundaries.push(Boundary {
            code,
            cycles,
            pc,
            word,
            span,
        });
    }

    /// Leaves for the engine with `reason` at the pc `pc`.
    fn leave_at(&mut self, pc: u32, reason: ExitReason) {
        let at = self.layout.pc;
        x64!(self.asm ; mov DWORD [r15 + at], pc.cast_signed());
        self.leave(reason);
    }

    /// Leaves for the engine with `reason`, the pc already in the context.
    fn leave(&mut self, reason: ExitReason) {
        let (at, exit) = (self.layout.reason, self.layout.exit as u64);
        x64!(self.asm
            ; mov DWORD [r15 + at], reason as i32
            ; mov rcx, QWORD exit.cast_signed()
            ; jmp rcx
        );
    }

    /// The exit to the pc `target` after `cycles` of the block, the state holding the rest of its key: a jump, chained
    /// to the target at its first use. Clobbers the host flags.
    pub fn exit_direct(&mut self, target: u32, cycles: u32) {
        let asm = &mut self.asm;
        let (unchained, after) = (asm.new_dynamic_label(), asm.new_dynamic_label());
        self.give_back(cycles);
        x64!(self.asm ; jmp =>unchained ; =>after);
        self.cold.push(Cold::Unchained(unchained, target, after));
    }

    /// The exit to the address in `target` after `cycles` of the block: through the indirect table, by the pc alone; a
    /// miss returns to the engine. Clobbers rax, rcx, and the host flags.
    pub fn exit_indirect(&mut self, target: HostReg, cycles: u32) {
        let miss = self.asm.new_dynamic_label();
        self.move_to_eax(target);
        self.give_back(cycles);
        let (table, mask) = (self.layout.table, self.layout.table_mask.cast_signed());
        x64!(self.asm
            ; mov ecx, eax
            ; shr ecx, 1
            ; and ecx, mask
            ; shl ecx, 4
            ; cmp DWORD [r15 + rcx + table], eax
            ; jne =>miss
            ; jmp QWORD [r15 + rcx + table + 8]
        );
        self.cold.push(Cold::Miss(miss));
    }

    /// The exit of a raise after `cycles` of the block. Clobbers rax, rcx, and the host flags.
    pub fn exit_raise(&mut self, kind: Raise, cycles: u32) {
        self.give_back(cycles);
        match kind {
            Raise::Exception(at) => self.leave_at(at, ExitReason::Raise),
            Raise::Target(target) => {
                self.move_to_eax(target);
                let pc = self.layout.pc;
                x64!(self.asm ; mov DWORD [r15 + pc], eax);
                self.leave(ExitReason::Lookup);
            }
            Raise::Breakpoint(at) => self.leave_at(at, ExitReason::Breakpoint),
        }
    }

    /// `mov eax, target` unless it is eax.
    fn move_to_eax(&mut self, target: HostReg) {
        if target != HostReg::Rax {
            x64!(self.asm ; mov eax, Rd(target.id()));
        }
    }

    /// A load of `width` from the address in eax into eax, zero-extended, through the address space; a fault stops
    /// the run at `fault`. Clobbers rcx, rdx, and the host flags; keeps the map.
    pub fn slow_load(&mut self, width: Width, align: Align, fault: FaultExit) {
        self.slow_call(self.layout.slow_load, slow_access(width, align), fault);
    }

    /// A store of the low `width` bytes of edx at the address in eax, through the address space; a fault stops the
    /// run at `fault`. Clobbers rax, rcx, rdx, and the host flags; keeps the map.
    pub fn slow_store(&mut self, width: Width, align: Align, fault: FaultExit) {
        x64!(self.asm ; mov ecx, edx);
        self.slow_call(self.layout.slow_store, slow_access(width, align), fault);
    }

    /// The call of the slow path at `function` with the address in eax and `access`, a store's value in ecx: the
    /// map's registers a call doesn't keep saved around it, the stack aligned to 16.
    fn slow_call(&mut self, function: usize, access: u32, fault: FaultExit) {
        for r in &self.layout.saved {
            x64!(self.asm ; push Rq(r.host().id()));
        }
        // An odd number of pushes leaves the stack 8 bytes off 16.
        let odd = self.layout.saved.len() % 2 == 1;
        if odd {
            x64!(self.asm ; lea rsp, [rsp - 8]);
        }
        let function = function as u64;
        x64!(self.asm
            ; mov esi, eax
            ; mov edx, DWORD access.cast_signed()
            ; mov rdi, r15
            ; mov rax, QWORD function.cast_signed()
            ; call rax
        );
        if odd {
            x64!(self.asm ; lea rsp, [rsp + 8]);
        }
        for r in self.layout.saved.iter().rev() {
            x64!(self.asm ; pop Rq(r.host().id()));
        }
        let label = self.asm.new_dynamic_label();
        x64!(self.asm ; bt rax, 32 ; jc =>label);
        self.cold.push(Cold::Fault(label, fault));
    }

    /// Writes the cold path `cold`.
    fn write_cold(&mut self, cold: Cold) {
        let (pc, patch) = (self.layout.pc, self.layout.patch);
        match cold {
            Cold::Partial(label, at, start) => {
                x64!(self.asm
                    ; =>label
                    ; lea rax, [=>start]
                    ; mov QWORD [r15 + patch], rax
                );
                self.give_back(0);
                self.leave_at(at, ExitReason::Partial);
            }
            Cold::Unchained(label, at, after) => {
                x64!(self.asm
                    ; =>label
                    ; mov DWORD [r15 + pc], at.cast_signed()
                    ; lea rax, [=>after]
                    ; mov QWORD [r15 + patch], rax
                );
                self.leave(ExitReason::Unchained);
            }
            Cold::Miss(label) => {
                x64!(self.asm ; =>label ; mov DWORD [r15 + pc], eax);
                self.leave(ExitReason::Miss);
            }
            Cold::Fault(label, exit) => {
                x64!(self.asm ; =>label);
                self.give_back(exit.cycles);
                self.leave_at(exit.pc, ExitReason::Fault);
            }
        }
    }

    /// The block's code, its exits written after it: its bytes, which the iterator takes out of the block, leaving it
    /// ready for the next one.
    ///
    /// # Errors
    /// The assembler's error of a label that doesn't resolve; [`BlockOut::clear`] then makes the block ready.
    pub fn finish(&mut self) -> Result<impl ExactSizeIterator<Item = u8> + '_, DynasmError> {
        for k in 0..self.cold.len() {
            self.write_cold(self.cold[k]);
        }
        self.cold.clear();
        self.asm.drain().map(Bytes)
    }
}

/// What only the output of `x86!` uses: where it writes. Not for an ISA author.
#[doc(hidden)]
pub mod __private {
    pub use super::Assembler;

    /// Where `x86!` writes an instruction that leaves the host flags alone.
    pub trait Assemble {
        /// The assembler.
        fn assembler(&mut self) -> &mut Assembler;
    }

    /// Where `x86!` may write an instruction that changes the host flags: only a scope of the ISA that may write them,
    /// its flag setter's or its flag-clobbering one.
    #[diagnostic::on_unimplemented(
        message = "`x86!` writes an instruction that changes the host flags only inside `set_flags` or `clobbers_flags`",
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
        MapReg::new(reg).unwrap()
    }

    fn layout() -> Layout {
        Layout {
            budget: 0,
            pc: 8,
            reason: 12,
            patch: 16,
            table: 64,
            table_mask: 0xFF,
            exit: 0x8000,
            slow_load: 0x9000,
            slow_store: 0xA000,
            saved: vec![map(HostReg::Rsi)],
            regions: Vec::new(),
        }
    }

    fn count(code: &[u8], needle: &[u8]) -> usize {
        code.windows(needle.len()).filter(|w| *w == needle).count()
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

    /// `add QWORD [r15 + 0], cycles`: the give-back of an exit: REX.W and B 49, `add r/m64, imm8` 83 /0 ib or, where the
    /// cycles don't fit, `imm32` 81 /0 id, `ModRM` 47 (mod 1, rm 7), and the 8-bit displacement (Intel SDM vol. 2, ADD).
    fn give_back(cycles: i32) -> Vec<u8> {
        match i8::try_from(cycles) {
            Ok(short) => vec![0x49, 0x83, 0x47, 0, short.cast_unsigned()],
            Err(_) => [&[0x49, 0x81, 0x47, 0][..], &cycles.to_le_bytes()].concat(),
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
        out.slow_load(Width::W32, Align::Natural, fault);
        let code: Vec<u8> = out.finish().unwrap().collect();
        for back in [1, 2, 3, 4, 1000] {
            assert_eq!(count(&code, &give_back(back)), 1, "{back}: {code:02x?}");
        }
        // The first bytes of any give-back, of 8 bits and of 32.
        let short = count(&code, &give_back(1)[..4]);
        let long = count(&code, &give_back(1000)[..4]);
        assert_eq!((short, long), (4, 1), "{code:02x?}");
    }

    /// A block's start is its check of the budget, `sub QWORD [r15], max; js`; the engine enters past it.
    #[test]
    fn a_block_starts_with_its_check_of_the_budget() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::MAX);
        out.exit_direct(0x200, 1);
        let mut check = Assembler::new(0);
        let (budget, max) = (0_i8, i32::MAX);
        x64!(check ; sub QWORD [BYTE r15 + budget], max);
        let check = check.finalize().unwrap();
        let entry = out.entry();
        let code: Vec<u8> = out.finish().unwrap().collect();
        assert_eq!(code[..check.len()], check[..]);
        assert_eq!(code[check.len()..check.len() + 2], [0x0F, 0x88]);
        assert_eq!(entry as usize, check.len() + 6);
    }

    /// The changes of the budget at offset 120 of the context (78): `sub r/m64, imm8` is REX.W 83 /5 ib and `add` 83 /0 ib,
    /// with `imm32` 81 /5 id and 81 /0 id (Intel SDM vol. 2, SUB, ADD); `[r15 + disp8]` is `ModRM` of mod 1 and rm 7, with
    /// REX.B (vol. 2, table 2-2): 6F for digit 5, 47 for digit 0, REX 49.
    #[test]
    fn a_change_of_the_budget_that_fits_takes_8_bits() {
        for (max, back, sub, add) in [
            (
                127,
                1,
                &[0x49, 0x83, 0x6F, 0x78, 127][..],
                &[0x49, 0x83, 0x47, 0x78, 1][..],
            ),
            (
                128,
                127,
                &[0x49, 0x81, 0x6F, 0x78, 128, 0, 0, 0],
                &[0x49, 0x83, 0x47, 0x78, 127],
            ),
            (
                0x0001_0000,
                128,
                &[0x49, 0x81, 0x6F, 0x78, 0, 0, 1, 0],
                &[0x49, 0x81, 0x47, 0x78, 128, 0, 0, 0],
            ),
        ] {
            let mut out = BlockOut::new(Layout {
                budget: 120,
                ..layout()
            });
            out.begin(0x100, BlockCycles::new(max));
            out.exit_direct(0x200, max - back);
            let entry = out.entry() as usize;
            let code: Vec<u8> = out.finish().unwrap().collect();
            assert_eq!(code[..sub.len()], *sub, "{max}");
            assert_eq!(code[entry..entry + add.len()], *add, "{back}");
        }
    }

    #[test]
    fn a_cleared_block_forgets_its_boundaries_and_its_max() {
        let mut out = BlockOut::new(layout());
        out.begin(0x100, BlockCycles::new(10));
        out.boundary(0x102, 5, 7, 1);
        let boundary = Boundary {
            code: out.entry(),
            cycles: BlockCycles::new(5),
            pc: 0x102,
            word: 7,
            span: 1,
        };
        assert_eq!((out.max().get(), out.boundaries()), (10, &[boundary][..]));
        out.clear();
        assert_eq!(out.max(), BlockCycles::MAX);
        assert_eq!((out.entry(), out.boundaries()), (0, &[][..]));
    }

    #[test]
    fn the_cycles_of_a_block_saturate_at_the_largest_immediate() {
        let largest = i32::MAX.cast_unsigned();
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

    /// Only the status flags and bit 1, which reads as 1, are ever in the flags register an entry loads: CF, PF, AF, ZF,
    /// SF, and OF; not TF, IF, DF, IOPL, NT, RF, AC, or ID (Intel SDM vol. 1 §3.4.3).
    #[test]
    fn host_flags_hold_the_status_flags_alone() {
        assert_eq!(HostFlags::new(u64::MAX).bits(), 0x8D7);
        assert_eq!(HostFlags::new(0).bits(), 2);
        assert_eq!(HostFlags::default().bits(), 2);
        for bit in [8, 9, 10, 12, 13, 14, 16, 17, 18, 19, 20, 21, 63] {
            assert_eq!(HostFlags::new(1 << bit).bits(), 2, "bit {bit}");
        }
    }

    /// Each status flag is its bit of the flags register, whatever the others are (Intel SDM vol. 1 §3.4.3).
    #[test]
    fn each_host_flag_is_its_bit() {
        let flags = |bits| {
            let f = HostFlags::new(bits);
            [f.carry(), f.zero(), f.sign(), f.overflow()]
        };
        for (i, bit) in [0, 6, 7, 11].into_iter().enumerate() {
            let only = core::array::from_fn(|k| k == i);
            assert_eq!(flags(1 << bit), only);
            assert_eq!(flags(!(1 << bit)), only.map(|b: bool| !b));
            assert_eq!(HostFlags::of(only).bits(), 1 << bit | 2);
        }
    }

    /// Each exit reason's word names it; the word after the last names none.
    #[test]
    fn an_exit_reason_word_names_its_reason() {
        for reason in [
            ExitReason::Stop,
            ExitReason::Unchained,
            ExitReason::Miss,
            ExitReason::Lookup,
            ExitReason::Raise,
            ExitReason::Fault,
            ExitReason::Breakpoint,
            ExitReason::Partial,
        ] {
            assert_eq!(ExitReason::try_from(reason as u32), Ok(reason));
        }
        assert_eq!(ExitReason::try_from(8), Err(InvalidExitReason(8)));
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

    /// A slow-path call keeps the stack aligned to 16: an odd number of saved registers adds 8 bytes,
    /// `lea rsp, [rsp - 8]` (48 8d 64 24 f8); an even number none.
    #[test]
    fn a_slow_path_call_keeps_the_stack_aligned() {
        let pad = [0x48, 0x8D, 0x64, 0x24, 0xF8];
        let fault = FaultExit { pc: 0, cycles: 0 };
        for (saved, pads) in [
            (vec![map(HostReg::Rsi)], 1),
            (vec![map(HostReg::Rsi), map(HostReg::Rdi)], 0),
        ] {
            let mut out = BlockOut::new(Layout { saved, ..layout() });
            out.slow_load(Width::W32, Align::Natural, fault);
            let code = out
                .finish()
                .map(Iterator::collect::<Vec<u8>>)
                .unwrap_or_default();
            assert_eq!(count(&code, &pad), pads, "{code:02x?}");
        }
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
            let mut code = out.finish().unwrap();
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
}
