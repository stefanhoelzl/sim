//! The translator's side of an ISA: [`Translate`] writes a block's x86-64 code into a [`BlockOut`], which holds the
//! assembler, writes the block's exits and its slow-path calls, and knows the context's layout
//! (specs/planned/handler-tier/translator.md). One `BlockOut` writes every block of a layout: its buffers are reserved
//! once and kept, so writing a block allocates nothing (specs/planned/vectors-and-speed/compile-buffers.md).
//!
//! ```text
//!  engine ──► BlockOut::new(layout) ──► clear ──► Translate::translate(code, key, out) ──► BlockOut::finish
//!                                         ▲         │ asm(), exit_*(), slow_*()             │ the code's bytes
//!                                         │         ▼                                       ▼
//!                                         └──── the next block ◄──────────────── the engine places them
//! ```
//!
//! The ABI of the code: [`BlockOut::CONTEXT`] holds the engine's context, [`BlockOut::STATE`] the core's state; rax,
//! rcx, and rdx are scratch; the ISA keeps guest state in the host registers of [`Translate::save_map`] across
//! blocks. Every exit leaves the state exact but for the registers of the map, which the engine's exit stub
//! stores.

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
/// through the exits of [`BlockOut`]. Every label it jumps to is defined in the block.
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
    /// The budget is spent at a block boundary: the run ends at the pc.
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
    pub host: i32,
}

/// The engine's layout of the context and the addresses a block's code reaches, as the engine gives them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    /// The offset of the budget, an `i64`: the cycles left before the deadline, less one.
    pub budget: i32,
    /// The offset of the `u32` pc an exit leaves.
    pub pc: i32,
    /// The offset of the `u32` [`ExitReason`].
    pub reason: i32,
    /// The offset of the `u64` address an unchained exit leaves: just past its jump, whose 32-bit displacement
    /// the engine patches.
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

/// A finished block's bytes, taken out of its assembler, and how many are left.
struct Bytes<I> {
    bytes: I,
    len: usize,
}

impl<I: Iterator<Item = u8>> Iterator for Bytes<I> {
    type Item = u8;

    fn next(&mut self) -> Option<u8> {
        let byte = self.bytes.next()?;
        self.len -= 1;
        Some(byte)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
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
    /// A stop at the pc.
    Stop(DynamicLabel, u32),
    /// A stop at the pc in eax.
    StopAt(DynamicLabel),
    /// An unchained exit to the pc, its jump's displacement just before the second label.
    Unchained(DynamicLabel, u32, DynamicLabel),
    /// A miss of the indirect table, the pc in eax.
    Miss(DynamicLabel),
    /// A fault of a slow-path call.
    Fault(DynamicLabel, FaultExit),
}

/// The code of one block as the ISA writes it: the assembler, the exits, the slow-path calls, and the layout of the
/// context.
#[derive(Debug)]
pub struct BlockOut {
    asm: Assembler,
    layout: Layout,
    cold: Vec<Cold>,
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
            asm: Assembler::new_with_capacity(0, CODE_BYTES, 0, 0, LABELS, 0, LABELS),
            layout,
            cold: Vec::with_capacity(LABELS),
        }
    }

    /// Makes the block ready for the next one: forgets the code, the labels, the relocations, and the exits written
    /// since the last [`BlockOut::finish`], or since an error of it, and keeps their buffers.
    pub fn clear(&mut self) {
        self.cold.clear();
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

    /// The regions the code is compiled for.
    #[must_use]
    pub fn regions(&self) -> &[RegionLayout] {
        &self.layout.regions
    }

    /// Takes `cycles` off the budget. Clobbers rcx and the host flags.
    fn charge(&mut self, cycles: u32) {
        let budget = self.layout.budget;
        x64!(self.asm
            ; mov ecx, DWORD cycles.cast_signed()
            ; sub QWORD [r15 + budget], rcx
        );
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

    /// The exit to the pc `target` after `cycles` of the block, the state holding the rest of its key: a stop
    /// if the budget is spent, else a jump, chained to the target at its first use. Clobbers rcx.
    pub fn exit_direct(&mut self, target: u32, cycles: u32) {
        let asm = &mut self.asm;
        let (stop, unchained, after) = (
            asm.new_dynamic_label(),
            asm.new_dynamic_label(),
            asm.new_dynamic_label(),
        );
        self.charge(cycles);
        x64!(self.asm ; js =>stop ; jmp =>unchained ; =>after);
        self.cold.push(Cold::Stop(stop, target));
        self.cold.push(Cold::Unchained(unchained, target, after));
    }

    /// The exit to the address in `target` after `cycles` of the block: a stop if the budget is spent, else through
    /// the indirect table, by the pc alone; a miss returns to the engine. Clobbers rax and rcx.
    pub fn exit_indirect(&mut self, target: HostReg, cycles: u32) {
        let (stop, miss) = (self.asm.new_dynamic_label(), self.asm.new_dynamic_label());
        self.move_to_eax(target);
        self.charge(cycles);
        let (table, mask) = (self.layout.table, self.layout.table_mask.cast_signed());
        x64!(self.asm
            ; js =>stop
            ; mov ecx, eax
            ; shr ecx, 1
            ; and ecx, mask
            ; shl ecx, 4
            ; cmp DWORD [r15 + rcx + table], eax
            ; jne =>miss
            ; jmp QWORD [r15 + rcx + table + 8]
        );
        self.cold.push(Cold::StopAt(stop));
        self.cold.push(Cold::Miss(miss));
    }

    /// The exit of a raise after `cycles` of the block. Clobbers rax and rcx.
    pub fn exit_raise(&mut self, kind: Raise, cycles: u32) {
        let pc = self.layout.pc;
        let reason = match kind {
            Raise::Exception(at) => {
                self.charge(cycles);
                x64!(self.asm ; mov DWORD [r15 + pc], at.cast_signed());
                ExitReason::Raise
            }
            Raise::Target(target) => {
                self.move_to_eax(target);
                self.charge(cycles);
                x64!(self.asm ; mov DWORD [r15 + pc], eax);
                ExitReason::Lookup
            }
            Raise::Breakpoint(at) => {
                self.charge(cycles);
                x64!(self.asm ; mov DWORD [r15 + pc], at.cast_signed());
                ExitReason::Breakpoint
            }
        };
        self.leave(reason);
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
            Cold::Stop(label, at) => {
                x64!(self.asm ; =>label ; mov DWORD [r15 + pc], at.cast_signed());
                self.leave(ExitReason::Stop);
            }
            Cold::StopAt(label) => {
                x64!(self.asm ; =>label ; mov DWORD [r15 + pc], eax);
                self.leave(ExitReason::Stop);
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
                self.charge(exit.cycles);
                x64!(self.asm ; mov DWORD [r15 + pc], exit.pc.cast_signed());
                self.leave(ExitReason::Fault);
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
        let len = self.asm.offset().0;
        let bytes = self.asm.drain()?;
        Ok(Bytes { bytes, len })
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
        ] {
            assert_eq!(ExitReason::try_from(reason as u32), Ok(reason));
        }
        assert_eq!(ExitReason::try_from(7), Err(InvalidExitReason(7)));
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
            let code = out.finish().unwrap();
            let len = code.len();
            let bytes: Vec<u8> = code.collect();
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
