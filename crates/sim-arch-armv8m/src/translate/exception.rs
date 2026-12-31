//! The two blocks the architecture emits beside its instructions' (specs/planned/exceptions/synchronous-exceptions.md,
//! "Armv8-M's blocks"; derived-exceptions.md): the exception block at a key of its own, which takes the exception the
//! state holds, and the return block at each `EXC_RETURN` address, which returns from one. The engine compiles each as
//! any block, at its first use after a flush; a raise reaches the exception block by its chained exit, a return the
//! return block through the indirect table; an exception decided where the engine asks what the core does
//! (`Translate::execution`) reaches the exception block by the state's key.
//!
//! With an FP context active the frame has room for it (specs/planned/floating-point/fp-context.md): the entry goes to
//! code behind the block's, which the FPU writes, and the return's key, whose `FType` names the frame, has the code
//! that loads it.
//!
//! ```text
//!  raise ──► exception block: SVCall, or take_exception's decision ──► PushStack ──► ExceptionTaken ──► handler
//!            a fault that left the block: take_exception's DerivedLateArrival ──► ExceptionTaken ──► the engine asks
//!  BX LR ──► return block: Thread mode? fetch fault ──► ExceptionReturn: deactivate, a pending exception due?
//!            ──► the tail chain, by the exception block; else PopStack ──► back, by the table
//! ```
//!
//! The common case, SVC in Thread mode with no exception active and no mask set, runs with no call into Rust: it can't
//! escalate, since every configurable priority is above the execution priority, 256, and its frame's stores are tested
//! once against the stack limits; with an exception pending, `take_exception` decides which is entered first.
//! Every other cause, a fault of an entry or a return, a return with an exception pending, and one from an interrupt
//! whose line is high call Rust (`exceptions.rs`), which writes the exception the entry takes into the state's
//! `exception`.
//! An interrupt's bits are cleared and set out of the line of a system exception's entry and return
//! (`translate::interrupt`). A fault of a frame's access or of the vector's load leaves the block for
//! `Translate::fault`, which records it in `derived`; the run comes back to the block's start, which tests it off its
//! common path. The run may have ended there, and an exception of higher priority pended, which `DerivedLateArrival`
//! doesn't compare: that entry has an `ExceptionTaken` of its own, whose exit is the one of a changed state, so that
//! the engine asks what is due before the handler's first instruction. The UNKNOWN registers of an entry keep their
//! values.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::__private::enc::Index;
use sim::Align;
use sim::memory::Width;
use sim::{BlockKey, HostReg, Raise};

use super::emitter::{Emitter, Rd, asm};
use super::fp::Mode;
use super::interrupt::IRQ0;
use super::memory::Extend;
use super::{FlagWord, MAP, MAP_FIELDS, Site};
use crate::exceptions::{EXC_RETURN_PREFIX, Frame, exception_return, take_exception};
use crate::fpu::reserve_fp_frame;
use crate::reset::LOCKUP_PC;
use crate::scs::SCS;
use crate::state::{Exception, ExecutionState, SV_CALL, TAKING, TAKING_NO_FRAME};
use crate::{Armv8m, Armv8mState};

/// The key of the exception block, which [`Translate::key`](sim::Translate::key) gives while the state holds a raised
/// exception: a word no instruction's key has, above EPSR.T, and the last address.
pub(crate) const EXCEPTION_KEY: BlockKey = BlockKey {
    pc: u32::MAX,
    word: 1 << 9,
};

/// `EXC_RETURN`'s SPSEL (bit 2) and Mode (bit 3) [DDI0553 rB.z §D1.2.96 p.1629].
const SPSEL: u32 = 1 << 2;
const MODE: u32 = 1 << 3;

/// The xPSR's IT bits, 26:25 and 15:10, and T, 24 [DDI0553 rB.z §D1.2.221 p.1817-1818].
const IT_BITS: i32 = 0x0600_FC00;
const T_BIT: i32 = 1 << 24;

/// The offsets of the state's fields the two blocks use.
#[derive(Clone, Copy, Debug)]
struct Words {
    exception: i32,
    derived: i32,
    ret: i32,
    active: i32,
    pending: i32,
    primask: i32,
    faultmask: i32,
    basepri: i32,
    control: i32,
    ipsr: i32,
    itstate: i32,
    t: i32,
    other_sp: i32,
    vtor: i32,
    exclusive: i32,
    event: i32,
    execution_state: i32,
    r12: i32,
}

/// The offsets of [`Words`].
const WORDS: Words = Words {
    exception: field!(exception),
    derived: field!(derived),
    ret: field!(ret),
    active: field!(active),
    pending: field!(pending),
    primask: field!(primask),
    faultmask: field!(faultmask),
    basepri: field!(basepri),
    control: field!(control),
    ipsr: field!(ipsr),
    itstate: field!(itstate),
    t: field!(t),
    other_sp: field!(other_sp),
    vtor: field!(vtor),
    exclusive: field!(exclusive),
    event: field!(event),
    execution_state: field!(execution_state),
    r12: sim::BlockOut::field(super::r_offset(12)),
};

/// The flag words N, Z, C, V, and Q with their bits in the xPSR, and GE with its lowest, bits 19:16 [DDI0553 rB.z
/// §D1.2.221 p.1817].
const FLAGS: [(FlagWord, i8); 6] = [
    (FlagWord::N, 31),
    (FlagWord::Z, 30),
    (FlagWord::C, 29),
    (FlagWord::V, 28),
    (FlagWord::Q, 27),
    (FlagWord::GE, 16),
];

/// The host register of guest register `n` of the map: R0 to R7 at 0 to 7, SP at 8, LR at 9.
fn host(k: usize) -> Rd {
    Rd(MAP[k].into())
}

/// The host registers of SP and LR.
pub(super) const SP_HOST: usize = 8;
const LR_HOST: usize = 9;

/// Where the code of an entry that stacks an FP context starts, and what it joins in the exception block: the entry's
/// `ExceptionTaken`, and the call that decides a derived exception; and the cycles of an entry that stores the context.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FpEntry {
    at: DynamicLabel,
    taken: DynamicLabel,
    decision: DynamicLabel,
    cost: u32,
}

/// The size of `frame` as a displacement of 8 bits.
const fn short_size(frame: Frame) -> i8 {
    frame.size().to_le_bytes()[0].cast_signed()
}

impl Emitter<'_> {
    /// The exception block at `site`: `CreateException` and `HandleException` [DDI0553 rB.z §E2.1.78, §E2.1.195] of a
    /// cause, then `ExceptionEntry` [§E2.1.119 p.1971] of the exception due; one decided already, where the engine
    /// asked, with its frame, or a tail chain's [§E2.1.400 p.2079], without; a derived exception's `DerivedLateArrival`
    /// [§E2.1.103 p.1962-1963], without; then `ExceptionTaken` [§E2.1.122 p.1973-1974] of the exception decided. An
    /// entry that stores an FP context costs `fp_cost`, every other one the site's.
    pub(super) fn exception_block(&mut self, site: &Site, fp_cost: u32) {
        self.begin(site);
        // The raising instruction left ITSTATE in its word, which the frame keeps; `ActivateException` clears it.
        self.it_word = None;
        let w = WORDS;
        let (other, push, taken, decision) =
            (self.label(), self.label(), self.label(), self.label());
        let svc = u32::from(Exception::Svc).cast_signed();
        let svcall = (TAKING | SV_CALL).cast_signed();
        // SVCall from Thread mode, no exception active, no mask set, none pending: the execution priority is 256, and
        // SVCall pends; the entry takes it.
        asm!(self
            ; cmp DWORD [r14 + w.exception], svc ; jne =>other
            ; mov eax, DWORD [r14 + w.active]
            ; or eax, DWORD [r14 + w.primask]
            ; or eax, DWORD [r14 + w.faultmask]
            ; or eax, DWORD [r14 + w.basepri]
            ; or eax, DWORD [r14 + w.pending]
            ; jnz =>other
            ; or DWORD [r14 + w.pending], 1 << SV_CALL
            ; mov DWORD [r14 + w.exception], svcall
            ; =>push
        );
        let fp = self.label();
        self.unit().choose_frame(self, fp);
        self.push_stack(decision, Frame::Basic);
        asm!(self; =>taken);
        let (interrupt, activated) = self.exception_taken();
        self.branch_back(site.cost, Rd(Index::RDX));
        self.activate_interrupt(interrupt, activated);
        asm!(self; =>other);
        let left = self.label();
        self.other_causes((push, taken), (decision, left));
        asm!(self; =>left);
        self.entry_left(site.cost);
        let entry = FpEntry {
            at: fp,
            taken,
            decision,
            cost: fp_cost,
        };
        self.unit().fp_entry(self, entry);
        self.ended = true;
    }

    /// The code of an entry with an FP context, CONTROL.FPCA 1: [`reserve_fp_frame`], then `PushStack` of the larger
    /// frame. With FPCCR.LSPEN 1 the frame's FP words are reserved, and the entry goes on as one with a basic frame.
    /// Else it checks CP10 for the interrupted code, NOCP its derived exception, stores the words [DDI0553 rB.z
    /// §E2.1.335 p.2062 lines 55-64], and has an `ExceptionTaken` of its own, whose exit charges them. The word at 0x64
    /// isn't written, which is IMPLEMENTATION DEFINED (line 68).
    pub(crate) fn write_fp_entry(&mut self, entry: FpEntry) {
        let sp = (host(SP_HOST).id(), super::short_field(MAP_FIELDS[SP_HOST]));
        let refused = self.label();
        asm!(self; =>entry.at ; mov DWORD [BYTE r14 + sp.1], Rd(sp.0));
        // #[gamma::skip(literal.int_increment, reason = "the callee ignores this argument")]
        self.out.call_state::<Armv8m>(reserve_fp_frame, 0);
        self.push_stack(entry.decision, Frame::Fp);
        self.if_reserved(entry.taken);
        self.cp10(Mode::Current, refused);
        self.store_fp_frame();
        let (interrupt, activated) = self.exception_taken();
        self.branch_back(entry.cost, Rd(Index::RDX));
        self.activate_interrupt(interrupt, activated);
        let nocp = u32::from(Exception::NoCp).cast_signed();
        asm!(self
            ; =>refused
            ; mov DWORD [r14 + WORDS.derived], nocp
            ; jmp =>entry.decision
        );
    }

    /// A fresh dynamic label.
    pub(super) fn label(&mut self) -> DynamicLabel {
        self.out.asm().new_dynamic_label()
    }

    /// Every case but an unmasked `SVCall` from Thread mode with none active or pending: a fault that left the block, at
    /// `left`; a cause not decided yet, and a frame below the limit, which the block finds without leaving, through the
    /// call of [`take_exception`] at `decision`, which decides or locks the core up; then the exception decided, with
    /// its frame from `push` on, or without it from `taken`.
    fn other_causes(
        &mut self,
        (push, taken): (DynamicLabel, DynamicLabel),
        (decision, left): (DynamicLabel, DynamicLabel),
    ) {
        let w = WORDS;
        let decided = self.label();
        let both = (TAKING | TAKING_NO_FRAME).cast_signed();
        let no_frame = TAKING_NO_FRAME.cast_signed();
        asm!(self
            ; cmp DWORD [r14 + w.derived], 0 ; jne =>left
            ; test DWORD [r14 + w.exception], both ; jnz =>decided
            ; =>decision
        );
        self.decide(take_exception, 0);
        asm!(self
            ; =>decided
            ; test DWORD [r14 + w.exception], no_frame ; jnz =>taken
            ; jmp =>push
        );
    }

    /// The entry that a fault left, after `cost` cycles: `DerivedLateArrival`, then `ExceptionTaken` of the exception it
    /// decided, and the exit of a changed state at the handler. The run may have ended at the fault and an exception of
    /// higher priority pended, so the engine asks before the handler's first instruction. A vector with bit 0 clear is
    /// the state's key there, whose block raises INVSTATE; one with the prefix takes the fetch's fault here, since in
    /// Handler mode the key at such a pc is a return's.
    fn entry_left(&mut self, cost: u32) {
        self.decide(take_exception, 0);
        let (interrupt, activated) = self.exception_taken();
        let fault = self.label();
        self.instruction_address(fault);
        self.out.exit_raise(Raise::StateAt(HostReg::Rax), cost);
        asm!(self; =>fault);
        self.fetch_fault(cost);
        self.activate_interrupt(interrupt, activated);
    }

    /// The call of `f`, a decision of the exception model, with the state and `arg`, the registers of the map in the
    /// state around it; where it locked the core up, the exit of a changed state at the lockup address, no cycles of
    /// the block charged.
    fn decide(&mut self, f: extern "C" fn(&mut Armv8mState, u32), arg: u32) {
        let w = WORDS;
        for (reg, at) in MAP.iter().zip(MAP_FIELDS) {
            let (r, at) = (Rd((*reg).into()).id(), super::short_field(at));
            asm!(self; mov DWORD [BYTE r14 + at], Rd(r));
        }
        self.out.call_state::<Armv8m>(f, arg);
        for (reg, at) in MAP.iter().zip(MAP_FIELDS) {
            let (r, at) = (Rd((*reg).into()).id(), super::short_field(at));
            asm!(self; mov Rd(r), DWORD [BYTE r14 + at]);
        }
        let running = self.label();
        let state = u32::from(ExecutionState::Running).cast_signed();
        asm!(self; cmp DWORD [r14 + w.execution_state], state ; je =>running);
        self.out.exit_raise(Raise::State(LOCKUP_PC), 0);
        asm!(self; =>running);
    }

    /// `PushStack` [DDI0553 rB.z §E2.1.335 p.2061-2062] of the frame `frame`, but for its FP words, then
    /// `ExceptionTaken`'s `EXC_RETURN` into LR: the frame's first 8 words at SP less its size, bit 2 cleared, RETPSR
    /// the xPSR with SPREALIGN, the old SP's bit 2; SP at the frame; `EXC_RETURN` 0xFFFFFFB8 from Thread mode,
    /// 0xFFFFFFB0 from Handler mode, less 0x10 for an FP frame, `FType` 0, SPSEL CONTROL.SPSEL, S, DCRS, and ES as
    /// without the Security Extension. A frame below the active stack's limit sets SP to the limit and records STKOF
    /// [§E2.1.12 p.1931 lines 23-39], whose derived exception the call at `decision` takes, and stacks no word but the
    /// return address and RETPSR ([`Self::stack_above_limit`]). A store that faults leaves the block, and the run comes
    /// back with STKERR (`Translate::fault`).
    fn push_stack(&mut self, decision: DynamicLabel, frame: Frame) {
        let w = WORDS;
        let (sp, lr) = (host(SP_HOST).id(), host(LR_HOST).id());
        let size = short_size(frame);
        let handler = (0xFFFF_FFA0 | frame.ftype()).cast_signed();
        let thread = handler | MODE.cast_signed();
        self.retpsr();
        asm!(self
            ; lea eax, [BYTE Rq(sp) - size]
            ; and eax, -5
        );
        let ok = self.label();
        self.below_limit(Rd(Index::RAX), Rd(Index::RCX), ok);
        let overflow = u32::from(Exception::StackOverflow).cast_signed();
        asm!(self
            ; mov Rd(sp), ecx
            ; mov DWORD [r14 + w.derived], overflow
        );
        self.stack_above_limit(decision);
        asm!(self
            ; jmp =>decision
            ; =>ok
            ; mov Rd(sp), eax
        );
        self.store_frame();
        asm!(self
            ; mov eax, thread
            ; mov edx, handler
            ; cmp DWORD [r14 + w.ipsr], 0
            ; cmovne eax, edx
            ; mov ecx, DWORD [r14 + w.control]
            ; and ecx, 2
            ; lea Rd(lr), [rax + rcx * 2]
        );
    }

    /// The stores of an entry whose frame, at the address in eax, lies below the limit in ecx, RETPSR in edx: RETPSR and
    /// the return address, the frame's last basic words, where they lie at or above it, else to `decision`. No other word
    /// is stored, though more may lie there: which are is IMPLEMENTATION DEFINED [DDI0553 rB.z §B3.21 RZLZG p.115-116],
    /// and the board stores these two (`fp-choices/limit-basic-8` and its neighbors of tests/vectors/programs). STKOF is
    /// in `derived` already; a store's fault leaves it there and adds STKERR (`Translate::fault`).
    fn stack_above_limit(&mut self, decision: DynamicLabel) {
        asm!(self
            ; add eax, 0x18
            ; cmp eax, ecx ; jb =>decision
        );
        let stage = self.out.stage();
        asm!(self; mov DWORD [rsp], eax ; add eax, 4);
        self.word_access(true);
        asm!(self; mov eax, DWORD [rsp] ; mov edx, DWORD [r14 + WORDS.ret]);
        self.word_access(true);
        self.out.unstage(stage);
    }

    /// The stores of the frame's first 8 words at SP, RETPSR in edx [DDI0553 rB.z §E2.1.335 p.2061 lines 32-41], in no
    /// architected order [§B3.19 p.113]: where the first memory a store takes holds the whole frame below its write
    /// limit, by one test, its words written in place; else each through the engine's access, from R0 at the lowest
    /// address up to RETPSR.
    fn store_frame(&mut self) {
        let w = WORDS;
        let (sp, lr) = (host(SP_HOST).id(), host(LR_HOST).id());
        self.before_access();
        let (slow, stored) = (self.label(), self.label());
        if let Some((memory, below)) = self.frame_memory(true, 0x20) {
            let (base, at) = (
                memory.base.wrapping_neg().cast_signed(),
                self.out.context_at(memory.host),
            );
            asm!(self
                ; lea ecx, [Rq(sp) + base]
                ; cmp ecx, below.cast_signed() ; jae =>slow
                ; mov rax, QWORD [rsp + at]
                ; add rax, rcx
                ; mov DWORD [rax + 0x1C], edx
            );
            for (k, at) in [0_i32, 4, 8, 12].into_iter().enumerate() {
                let r = host(k).id();
                asm!(self; mov DWORD [rax + at], Rd(r));
            }
            asm!(self
                ; mov ecx, DWORD [r14 + w.r12] ; mov DWORD [rax + 0x10], ecx
                ; mov DWORD [rax + 0x14], Rd(lr)
                ; mov ecx, DWORD [r14 + w.ret] ; mov DWORD [rax + 0x18], ecx
                ; jmp =>stored
            );
        }
        // The words into a stage, then a loop of the engine's access, its offset in the stage's word past them.
        asm!(self; =>slow);
        let stage = self.out.stage();
        asm!(self; mov DWORD [rsp + 0x1C], edx);
        for (k, at) in [0_i32, 4, 8, 12].into_iter().enumerate() {
            let r = host(k).id();
            asm!(self; mov DWORD [rsp + at], Rd(r));
        }
        asm!(self
            ; mov ecx, DWORD [r14 + w.r12] ; mov DWORD [rsp + 0x10], ecx
            ; mov DWORD [rsp + 0x14], Rd(lr)
            ; mov ecx, DWORD [r14 + w.ret] ; mov DWORD [rsp + 0x18], ecx
        );
        self.frame_loop(true);
        self.out.unstage(stage);
        asm!(self; =>stored);
    }

    /// The engine's access of each word of the frame at SP, its value at the same offset of the open stage, a store's
    /// from it if `write`, a load's into it: a loop, its offset in the stage's word 8.
    fn frame_loop(&mut self, write: bool) {
        let sp = host(SP_HOST).id();
        let next = self.label();
        asm!(self; mov DWORD [rsp + 0x20], 0 ; =>next ; mov ecx, DWORD [rsp + 0x20] ; lea eax, [Rq(sp) + rcx]);
        if write {
            asm!(self; mov edx, DWORD [rsp + rcx]);
        }
        self.word_access(write);
        if !write {
            asm!(self; mov ecx, DWORD [rsp + 0x20] ; mov DWORD [rsp + rcx], eax);
        }
        asm!(self
            ; add DWORD [rsp + 0x20], 4
            ; cmp DWORD [rsp + 0x20], 0x20
            ; jb =>next
        );
    }

    /// RETPSR into edx [DDI0553 rB.z §E2.1.335 p.2061 lines 26-27]: N, Z, C, V, Q, IT, T, GE, IPSR, and SPREALIGN, the
    /// stack pointer's bit 2, at bit 9 [DDI0553 rB.z §D1.2.221 p.1817-1818].
    fn retpsr(&mut self) {
        let w = WORDS;
        let sp = host(SP_HOST).id();
        let rcx = Rd(Index::RCX);
        asm!(self; xor edx, edx);
        for (word, bit) in FLAGS {
            word.load(self, rcx);
            asm!(self; shl ecx, bit ; or edx, ecx);
        }
        asm!(self
            ; mov ecx, DWORD [r14 + w.t] ; shl ecx, 24 ; or edx, ecx
            ; mov ecx, DWORD [r14 + w.itstate]
            ; mov eax, ecx ; and eax, 3 ; shl eax, 25 ; or edx, eax
            ; and ecx, 0xFC ; shl ecx, 8 ; or edx, ecx
            ; or edx, DWORD [r14 + w.ipsr]
            ; mov ecx, Rd(sp) ; and ecx, 4 ; shl ecx, 7 ; or edx, ecx
        );
    }

    /// `ExceptionTaken` [DDI0553 rB.z §E2.1.122 p.1973-1974] of the exception decided, its number in the low half
    /// of the state's `exception`, `EXC_RETURN` in LR already: the vector, a data load at VTOR + 4n [§E2.1.426 p.2091],
    /// whose fault leaves the block with VECTTBL (`Translate::fault`); `ActivateException` [§E2.1.16 p.1932-1933]:
    /// IPSR, ITSTATE 0, CONTROL.FPCA and SPSEL 0, the exception active and no longer pending; the local monitor open,
    /// the event register set, and EPSR.T the vector's bit 0. The vector stays in eax and EPSR.T in edx, for the branch
    /// to the handler. The pending bits stay what waits. An interrupt's bits are its own code's, which the caller
    /// writes after the block's exit, by [`Self::activate_interrupt`] with the two labels. The FP check's word stays:
    /// with FPCA 1 it is 0 already, by [`reserve_fp_frame`] or by [`exception_return`]'s tail chain, and with FPCA 0
    /// what it says of the code before holds in the handler, which is privileged (the invariant `fp-ready`).
    fn exception_taken(&mut self) -> (DynamicLabel, DynamicLabel) {
        let w = WORDS;
        let sp = host(SP_HOST).id();
        let (interrupt, activated) = (self.label(), self.label());
        // Every bit of CONTROL but nPRIV.
        let kept = !(self.control_bits() & !1);
        // The tail chain joins here: ITSTATE is cleared before the vector's load, by its access.
        self.it_word = None;
        asm!(self
            ; movzx ecx, WORD [r14 + w.exception]
            ; mov eax, DWORD [r14 + w.vtor]
            ; lea eax, [rax + rcx * 4]
        );
        self.load(Width::W32, Extend::Zero, Align::Any, Rd(Index::RAX));
        asm!(self
            ; test DWORD [r14 + w.control], 2 ; jz >main
            ; cmp DWORD [r14 + w.ipsr], 0 ; jne >main
            ; mov ecx, DWORD [r14 + w.other_sp]
            ; mov DWORD [r14 + w.other_sp], Rd(sp)
            ; mov Rd(sp), ecx
            ; main:
            ; and DWORD [r14 + w.control], kept
            ; movzx ecx, WORD [r14 + w.exception]
            ; mov DWORD [r14 + w.ipsr], ecx
            ; cmp ecx, IRQ0 ; jae =>interrupt
            ; mov edx, DWORD [r14 + w.pending] ; btr edx, ecx ; mov DWORD [r14 + w.pending], edx
            ; mov edx, DWORD [r14 + w.active] ; bts edx, ecx ; mov DWORD [r14 + w.active], edx
            ; =>activated
            ; mov DWORD [r14 + w.exclusive], 0
            ; mov DWORD [r14 + w.event], 1
            ; mov DWORD [r14 + w.exception], 0
            ; mov edx, eax ; and edx, 1 ; mov DWORD [r14 + w.t], edx
        );
        (interrupt, activated)
    }

    /// The branch to the address in eax, its bit 0 cleared, after `cost` cycles: the fetch's fault where it has the
    /// prefix, as `FetchInstr` fetches before it tests EPSR.T [DDI0553 rB.z §E2.1.137 p.1981]; the engine's lookup where
    /// `simple` is 0, a key the indirect table doesn't name; else through the table.
    fn branch_back(&mut self, cost: u32, simple: Rd) {
        let (fault, lookup) = (self.label(), self.label());
        let s = simple.id();
        self.instruction_address(fault);
        asm!(self; test Rd(s), Rd(s) ; jz =>lookup);
        self.out.exit_indirect(HostReg::Rax, cost);
        asm!(self; =>lookup);
        self.out.exit_raise(Raise::Target(HostReg::Rax), cost);
        asm!(self; =>fault);
        self.fetch_fault(cost);
    }

    /// Clears bit 0 of the address in eax, and goes to `fault` where it has the prefix.
    fn instruction_address(&mut self, fault: DynamicLabel) {
        asm!(self
            ; and eax, -2
            ; cmp eax, EXC_RETURN_PREFIX.cast_signed() ; jae =>fault
        );
    }

    /// The return block of the `EXC_RETURN` value `value`, its key's address, at `site`: in Thread mode the address of a
    /// branch, which `FetchInstr` fetches, IACCVIOL, EPSR.T as the branch's bit 0 set it (`BranchCall` [DDI0553 rB.z
    /// §E2.1.33 p.1937]); in Handler mode `ExceptionReturn` [§E2.1.121 p.1972-1973]: `ValidateExceptionReturn` [§E2.1.420
    /// p.2089-2090], CONTROL.SPSEL, `DeActivate` [§E2.1.91 p.1953-1954], with an exception pending the
    /// `PendingExceptionDetails` of [`exception_return`] (lines 44-55), then `PopStack` [§E2.1.330 p.2056-2058]. A load
    /// of the frame that faults leaves the block, and the run comes back with UNSTKERR in `derived`
    /// (`Translate::fault`), tested first. INVPC, UNSTKERR, an exception pending, and an interrupt whose line is high go
    /// to that function, which takes a fault while returning as `HandleExceptionTransitions` does [§E2.1.196
    /// p.2011-2012 lines 17-92] and decides the tail chain, which the exception block takes; an exception pending but
    /// not due leaves the return to `PopStack`. It reads only Mode, SPSEL, and, by the FPU, `FType` of the value: S,
    /// ES, DCRS, the reserved bits 23:7, and bit 1, UNPREDICTABLE where they differ from those without the Security
    /// Extension [§E2.1.420 p.2089 lines 8-15], are ignored, the simulator's choice
    /// (specs/hardware/cortex-m33/ref/tzen0.md, section 2). The FPU ends the handler's FP context (lines 27-42) before
    /// CONTROL.FPCA becomes the frame's, once, and not where the returning exception isn't active. A return that loads
    /// an FP context costs `fp_cost`, every other one the site's.
    pub(super) fn return_block(&mut self, value: u32, site: &Site, fp_cost: u32) {
        self.begin(site);
        let w = WORDS;
        let (thread, inactive, invpc) = (self.label(), self.label(), self.label());
        let (decision, pop) = (self.label(), self.label());
        let (interrupt, pending) = (self.label(), self.label());
        asm!(self
            ; cmp DWORD [r14 + w.derived], 0 ; jne =>decision
            ; mov eax, DWORD [r14 + w.ipsr] ; test eax, eax ; jz =>thread
            ; mov ecx, DWORD [r14 + w.active]
            ; cmp eax, IRQ0 ; jae =>interrupt
            ; bt ecx, eax ; jnc =>inactive
        );
        self.unit().clear_on_return(self);
        self.set_control(value);
        self.deactivate(|x| asm!(x; btr ecx, eax));
        asm!(self
            ; =>pending
            ; cmp DWORD [r14 + w.pending], 0 ; jne =>decision
            ; =>pop
        );
        self.pop_stack((value, site.cost, fp_cost), (invpc, decision));
        asm!(self; =>interrupt);
        self.interrupt_active(inactive);
        self.unit().clear_on_return(self);
        // #[gamma::skip(expr.increment, reason = "bit 0 of the value, which `set_control` doesn't read")]
        self.set_control(value);
        self.deactivate(Self::clear_interrupt);
        self.sample_line(decision);
        asm!(self; jmp =>pending);
        asm!(self; =>thread ; mov eax, value.cast_signed());
        self.fetch_fault(0);
        asm!(self; =>inactive);
        self.deactivate(|_| {});
        self.set_control(value);
        let invpc_cause = u32::from(Exception::InvPc).cast_signed();
        asm!(self
            ; =>invpc
            ; mov DWORD [r14 + w.exception], invpc_cause
            ; =>decision
        );
        self.decide(exception_return, value);
        asm!(self; cmp DWORD [r14 + w.exception], 0 ; je =>pop);
        self.out.exit_raise(Raise::Exception(value), site.cost);
        self.ended = true;
    }

    /// CONTROL.SPSEL from `value`'s SPSEL [DDI0553 rB.z §E2.1.121 p.1972 lines 19-22], and, with an FPU, CONTROL.FPCA
    /// NOT its `FType` [§E2.1.330 p.2058 line 150], also where a fault of the return locks the core up [§E2.1.196 p.2012
    /// line 58]: written here, by the same instruction where it can be, since nothing reads it before the end of the
    /// return, and a tail chain clears it.
    fn set_control(&mut self, value: u32) {
        let control = WORDS.control;
        let spsel = if value & SPSEL == 0 { 0 } else { 2 };
        // #[gamma::skip(expr.increment, reason = "bit 0 of the value, a block's address, is 0, so one more changes it alone")]
        let set = self.unit().frame(value).fpca().cast_signed() | spsel;
        let clear = self.control_bits() & !1 & !set;
        // #[gamma::skip(cond.always_true, reason = "a shortcut: the instruction of no bit changes nothing, and nPRIV, bit 0, is never one")]
        // #[gamma::skip(literal.int_increment, reason = "a shortcut: the instruction of no bit changes nothing, and nPRIV, bit 0, is never one")]
        if clear != 0 {
            asm!(self; and DWORD [r14 + control], !clear);
        }
        // #[gamma::skip(cond.always_true, reason = "a shortcut: the instruction of no bit changes nothing, and nPRIV, bit 0, is never one")]
        // #[gamma::skip(literal.int_increment, reason = "a shortcut: the instruction of no bit changes nothing, and nPRIV, bit 0, is never one")]
        if set != 0 {
            asm!(self; or DWORD [r14 + control], set);
        }
    }

    /// `DeActivate` [DDI0553 rB.z §E2.1.91 p.1953-1954], the state's word `active` in ecx: with the raw execution
    /// priority -1, `HardFault` active, `HardFault`'s bit cleared; else the returning exception's, by `clear`, which
    /// changes ecx, nothing for one that isn't active, and FAULTMASK. No NMI is active: nothing raises one.
    fn deactivate(&mut self, clear: impl FnOnce(&mut Self)) {
        let w = WORDS;
        let (hard, done) = (self.label(), self.label());
        asm!(self; test ecx, 8 ; jnz =>hard);
        clear(self);
        asm!(self
            ; mov DWORD [r14 + w.faultmask], 0
            ; jmp =>done
            ; =>hard
            ; and ecx, -9
            ; =>done
            ; mov DWORD [r14 + w.active], ecx
        );
    }

    /// `PopStack(value)` [DDI0553 rB.z §E2.1.330 p.2056-2058] after `cost` cycles, or `fp_cost` where it loads an FP
    /// context, a refused load of its frame to `decision`: the frame from the stack of the mode and CONTROL.SPSEL it
    /// returns to, R0 to R3, R12, LR, the pc, and RETPSR; INVPC to `invpc` where RETPSR's IPSR doesn't match the mode;
    /// of an FP frame, nothing more where LSPACT is 1, which it clears, since the registers still hold the context,
    /// else CP10's check for the mode it returns to, NOCP to `decision`, and S0 to S15 and FPSCR (lines 99-131); then
    /// the frame consumed with SPREALIGN, GE, IPSR, EPSR.T, N, Z, C, V, Q, and ITSTATE restored, the local monitor open
    /// and the event register set [§E2.1.121 p.1973 lines 72-76], and the branch back.
    fn pop_stack(
        &mut self,
        (value, cost, fp_cost): (u32, u32, u32),
        (invpc, decision): (DynamicLabel, DynamicLabel),
    ) {
        let process = value & (MODE | SPSEL) == MODE | SPSEL;
        // #[gamma::skip(expr.increment, reason = "bit 0 of the value, a block's address, is 0, so one more changes it alone")]
        let frame = self.unit().frame(value);
        if process {
            self.swap_stacks();
        }
        self.load_frame(decision);
        let back = self.label();
        if value & MODE == 0 {
            asm!(self; test edx, 0x1FF ; jnz =>back);
        } else {
            asm!(self; test edx, 0x1FF ; jz =>back);
        }
        if process {
            self.swap_stacks();
        }
        asm!(self; jmp =>invpc ; =>back);
        if frame == Frame::Basic {
            self.restore(cost, frame);
            return;
        }
        let (load, refused) = (self.label(), self.label());
        self.unless_held(load);
        self.restore(cost, frame);
        asm!(self; =>load);
        let mode = if value & MODE == 0 {
            Mode::Handler
        } else {
            Mode::Thread
        };
        self.cp10(mode, refused);
        self.load_fp_frame(decision);
        self.restore(fp_cost, frame);
        asm!(self; =>refused);
        if process {
            self.swap_stacks();
        }
        let nocp = u32::from(Exception::NoCp).cast_signed();
        asm!(self
            ; mov DWORD [r14 + WORDS.exception], nocp
            ; jmp =>decision
        );
    }

    /// The loads of the frame's first 8 words at SP [DDI0553 rB.z §E2.1.330 p.2057 lines 51-58], every one before a
    /// register's write: R0 to R3, R12, and LR into their places, the pc into eax, RETPSR into edx. Where the first
    /// memory a load takes holds the whole frame, by one test, its words read in place; else each through the engine's
    /// access, into a stage. A frame with a word among the core's own registers is refused before a load, UNSTKERR
    /// through the call at `decision`: one of the outcomes that [§B8.2 p.267, RRJHJ] allows, and the board's
    /// (specs/architecture/interrupts.md, "Decisions").
    fn load_frame(&mut self, decision: DynamicLabel) {
        let w = WORDS;
        let (sp, lr) = (host(SP_HOST).id(), host(LR_HOST).id());
        self.before_access();
        let (slow, loaded) = (self.label(), self.label());
        if let Some((memory, below)) = self.frame_memory(false, 0x20) {
            let (base, at) = (
                memory.base.wrapping_neg().cast_signed(),
                self.out.context_at(memory.host),
            );
            asm!(self
                ; lea ecx, [Rq(sp) + base]
                ; cmp ecx, below.cast_signed() ; jae =>slow
                ; mov rax, QWORD [rsp + at]
                ; add rax, rcx
            );
            for (k, at) in [0_i32, 4, 8, 12].into_iter().enumerate() {
                let r = host(k).id();
                asm!(self; mov Rd(r), DWORD [rax + at]);
            }
            asm!(self
                ; mov ecx, DWORD [rax + 0x10] ; mov DWORD [r14 + w.r12], ecx
                ; mov Rd(lr), DWORD [rax + 0x14]
                ; mov edx, DWORD [rax + 0x1C]
                ; mov eax, DWORD [rax + 0x18]
                ; jmp =>loaded
            );
        }
        asm!(self; =>slow);
        // #[gamma::skip(literal.int_decrement, reason = "the same frames, whose addresses are multiples of 4, but for the one that ends with the space's first word, which has no register: loaded, it is UNSTKERR too")]
        // #[gamma::skip(literal.int_increment, reason = "the same frames, whose addresses are multiples of 4")]
        self.refuse_own_registers((0, 0x20), decision);
        let stage = self.out.stage();
        self.frame_loop(false);
        for (k, at) in [0_i32, 4, 8, 12].into_iter().enumerate() {
            let r = host(k).id();
            asm!(self; mov Rd(r), DWORD [rsp + at]);
        }
        asm!(self
            ; mov ecx, DWORD [rsp + 0x10] ; mov DWORD [r14 + w.r12], ecx
            ; mov Rd(lr), DWORD [rsp + 0x14]
            ; mov eax, DWORD [rsp + 0x18]
            ; mov edx, DWORD [rsp + 0x1C]
        );
        self.out.unstage(stage);
        asm!(self; =>loaded);
    }

    /// UNSTKERR through the call at `decision` where one of the `bytes` bytes of words at SP plus `at` is among the
    /// core's own registers, else on. Clobbers ecx.
    pub(super) fn refuse_own_registers(&mut self, (at, bytes): (u32, u32), decision: DynamicLabel) {
        let sp = host(SP_HOST).id();
        // The stack pointers whose frame has a word in the space, from its last word at the first one on.
        // #[gamma::skip(literal.int_decrement, reason = "the same frames, whose addresses are multiples of 4, but for the one that ends with the space's first word, which has no register: loaded, it is UNSTKERR too")]
        // #[gamma::skip(literal.int_increment, reason = "the same frames, whose addresses are multiples of 4, but for the one that ends with the space's first word, which has no register: loaded, it is UNSTKERR too")]
        // #[gamma::skip(literal.int_to_one, reason = "the same frames, whose addresses are multiples of 4, but for the one that ends with the space's first word, which has no register: loaded, it is UNSTKERR too")]
        let span = bytes - 4;
        let first = SCS.start - span - at;
        let unstacking = u32::from(Exception::UnstackingError).cast_signed();
        let load = self.label();
        asm!(self
            ; lea ecx, [Rq(sp) + first.wrapping_neg().cast_signed()]
            ; cmp ecx, (SCS.end - SCS.start + span).cast_signed() ; jae =>load
            ; mov DWORD [r14 + WORDS.derived], unstacking
            ; jmp =>decision
            ; =>load
        );
    }

    /// Swaps the active stack pointer with the other one.
    fn swap_stacks(&mut self) {
        let (other, sp) = (WORDS.other_sp, host(SP_HOST).id());
        asm!(self
            ; mov ecx, DWORD [r14 + other]
            ; mov DWORD [r14 + other], Rd(sp)
            ; mov Rd(sp), ecx
        );
    }

    /// The end of `PopStack` with the pc in eax and RETPSR in edx, and the branch back after `cost` cycles: the frame
    /// `frame` consumed, its bytes OR SPREALIGN [DDI0553 rB.z §E2.1.62 p.1947]; GE, IPSR, EPSR.T, APSR\[31:27\], and
    /// ITSTATE from RETPSR (lines 159-167). EPSR.T 0 or ITSTATE not 0 is a key the indirect table doesn't name.
    fn restore(&mut self, cost: u32, frame: Frame) {
        let w = WORDS;
        let (sp, size) = (host(SP_HOST).id(), short_size(frame));
        asm!(self
            ; mov ecx, edx ; and ecx, 0x200 ; shr ecx, 7
            ; lea Rd(sp), [BYTE Rq(sp) + size] ; or Rd(sp), ecx
        );
        let rcx = Rd(Index::RCX);
        for (word, bit) in FLAGS {
            // A flag's one bit, GE's four.
            let mask = if bit == 16 { 0xF } else { 1 };
            asm!(self; mov ecx, edx ; shr ecx, bit ; and ecx, mask);
            word.store_low(self, rcx);
        }
        asm!(self
            ; mov ecx, edx ; and ecx, 0x1FF ; mov DWORD [r14 + w.ipsr], ecx
            ; mov ecx, edx ; shr ecx, 24 ; and ecx, 1 ; mov DWORD [r14 + w.t], ecx
            ; mov ecx, edx ; shr ecx, 25 ; and ecx, 3 ; mov DWORD [r14 + w.itstate], ecx
            ; mov ecx, edx ; shr ecx, 8 ; and ecx, 0xFC ; or DWORD [r14 + w.itstate], ecx
            ; mov DWORD [r14 + w.exclusive], 0
            ; mov DWORD [r14 + w.event], 1
            ; and edx, IT_BITS | T_BIT
            ; xor edx, T_BIT
            ; sete dl
            ; movzx edx, dl
        );
        self.it_word = None;
        self.check_again();
        self.branch_back(cost, Rd(Index::RDX));
    }
}
