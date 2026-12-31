//! The FP registers and the FP check in the generated code (specs/planned/floating-point/fp-state.md, "How"): only this
//! module knows their offsets (`field!` refuses `fp`). The check tests the state's word `ready` and calls
//! [`execute_fp_check`] where it is 0, on a cold path, which raises NOCP where the word is 0 after it too. The emitter
//! tracks that the check holds, so the FP instructions behind it have no test, until a writer of what the word mirrors,
//! a boundary of a stepping version, or a path that joins without it. The code of an instruction that rounds, compares,
//! or converts is `translate::native`'s.
//!
//! ```text
//!        cmp [ready], 0 ; je cold       the first FP instruction of a block
//!  back: ...
//!  cold: execute_fp_check ; cmp [ready], 0 ; jne back ; SAVING: the save block ; NOCP
//! ```
//!
//! And the moves of an interrupted FP context, S0 to S15 and FPSCR, 17 words
//! (specs/planned/floating-point/fp-context.md, "How"): those of an entry's and a return's frame, which
//! `translate::exception` places, and the lazy save's, a block of its own at [`SAVE_KEY`], which the FP check leaves to
//! and which goes back to the instruction, whose check runs again.
//!
//! ```text
//!  save block:  a fault in `derived`? ──yes──► take_preserve_fp_exception ──► taken | locked up | pended ──► the engine
//!                 │ no                         ▲ LSPERR (`Translate::fault`)                              asks
//!                 ├─ one memory holds the words: stores in place ──► LSPACT 0 ──► the instruction, by the table
//!                 └─ else the engine's accesses ──► LSPACT 0 ──► the engine asks ──► the instruction
//! ```

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::__private::enc::Index;
use sim::{Arg, BlockKey, BlockOut, ColdLabel, EndAt, HostReg, Raise};

use super::emitter::{Emitter, Rd, asm};
use super::exception::SP_HOST;
use super::flags::{Keep, Tracker};
use super::memory::{Cold, Path};
use super::{MAP, Site};
use crate::descriptions::fp::FPSCR_BITS;
use crate::exceptions::take_preserve_fp_exception;
use crate::fpu::{CLRONRET, FPCA, FpState, LSPACT, LSPEN, execute_fp_check};
use crate::{Armv8m, CostClass, Exception};

/// The displacements of S0, FPSCR, and the check's word from the state register.
const S0: i32 = BlockOut::field(FpState::S_AT);
pub(super) const FPSCR: i32 = BlockOut::field(FpState::FPSCR_AT);
pub(super) const READY: i32 = BlockOut::field(FpState::READY_AT);
/// And of CPACR, FPCCR, and FPCAR.
const CPACR: i32 = BlockOut::field(FpState::CPACR_AT);
const FPCCR: i32 = BlockOut::field(FpState::FPCCR_AT);
const FPCAR: i32 = BlockOut::field(FpState::FPCAR_AT);

/// The key of the save block, which [`Translate::key`](sim::Translate::key) gives while the state's `exception` is
/// `SAVING`: a word no other key has, and the last address.
pub(super) const SAVE_KEY: BlockKey = BlockKey {
    pc: u32::MAX,
    word: 1 << 10,
};

/// The cost class of the lazy save, its 17 words stored.
pub(super) const SAVE_CLASS: CostClass = CostClass::FpStoreMultiple(17);

/// The word of the save block's exit for the engine: ITSTATE is in the state (`emitter::stopped`), where alone the
/// block, which every FP instruction shares, finds it.
pub(super) const IT_IN_STATE: u32 = 1 << 9;

/// The bytes of S0 to S15, those of the 17 words, and the offset of the words in a frame.
const SINGLES: u32 = 0x40;
const CONTEXT: u32 = SINGLES + 4;
const IN_FRAME: u32 = 0x20;

/// The mode by which CP10's check finds the privilege: of an FP context's move, or of a word that doesn't execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// The current one, by IPSR.
    Current,
    /// Thread mode, which a return goes to: CONTROL.nPRIV's.
    Thread,
    /// Handler mode, which a return goes to: privileged.
    Handler,
}

/// The displacement of S`n`, `n` below 32.
pub(super) const fn s_field(n: u32) -> i32 {
    S0 + 4 * n.cast_signed()
}

/// The `n` of S`n` at the displacement `at`: the inverse of [`s_field`].
pub(super) const fn s_number(at: i32) -> u32 {
    ((at - S0) / 4).cast_unsigned()
}

/// S`n` as an argument of a soft-float operation.
pub(crate) const fn s_arg(n: u32) -> Arg {
    Arg::Field(s_field(n))
}

/// The cold path of an FP check, at the instruction's address `pc` after `cycles` of the block, its raise's included.
#[derive(Clone, Copy, Debug)]
pub(super) struct Check {
    label: ColdLabel,
    back: DynamicLabel,
    pc: u32,
    cycles: u32,
    /// The cycles of the block before the instruction, which alone a lazy save charges.
    before: u32,
    /// The instruction's ITSTATE, and what the code before it knows of the state word's.
    it: u8,
    it_word: Option<u8>,
    /// Where the flags are at the check.
    flags: Tracker,
    /// Whether the instruction executes behind it: else CP10's check is all of it.
    executes: bool,
}

impl Emitter<'_> {
    /// The FP check of the instruction, before anything else it does: no code where the code before it made the check.
    pub(super) fn fp_check(&mut self) {
        self.check(true);
        self.fp_ready = true;
    }

    /// The check of a word that doesn't execute: CP10's alone (`CheckDecodeFaults` [DDI0553 rB.z §E2.1.46 p.1941]), which
    /// the decode makes, with no `ExecuteFPCheck`, the operation's: it saves nothing and makes no context, and the next FP
    /// instruction makes its own check, but where one before this did.
    pub(super) fn cp10_check(&mut self) {
        self.check(false);
    }

    /// The test of the check's word, 1 only where CP10 lets the code run FP instructions, before its cold path.
    fn check(&mut self, executes: bool) {
        self.observed.fp_check = true;
        if self.fp_ready {
            return;
        }
        self.clobber();
        let (label, back) = (self.out.cold_label(), self.out.asm().new_dynamic_label());
        asm!(self
            ; cmp DWORD [r14 + READY], 0 ; je =>label.label()
            ; =>back
        );
        self.push_cold(Cold::of(Path::FpCheck(Check {
            label,
            back,
            pc: self.site.pc,
            cycles: self.site.cycles.saturating_add(self.site.exception),
            before: self.site.cycles,
            it: self.itstate.bits(),
            it_word: self.it_word,
            flags: self.flags,
            executes,
        })));
    }

    /// The cold path of `check`: the call, which reads and writes no register of the map, then back; or, the state as
    /// before the instruction, its flags and ITSTATE in their words, to the save block, which the exit of a raise
    /// reaches by the state's key, the instruction's address in `ret`; or NOCP at it. Of a word that doesn't execute,
    /// CP10's test, then back or NOCP.
    pub(super) fn write_fp_check(&mut self, check: Check) {
        let (back, nocp) = (check.back, self.label());
        self.out.bind_cold(check.label);
        if check.executes {
            // #[gamma::skip(literal.int_increment, reason = "the callee ignores this argument")]
            self.out.call_state::<Armv8m>(execute_fp_check, 0);
            asm!(self ; cmp DWORD [r14 + READY], 0 ; jne =>back);
        } else {
            self.cp10(Mode::Current, nocp);
            asm!(self ; jmp =>back ; =>nocp);
        }
        (self.flags, self.it_word, self.keep) = (check.flags, check.it_word, Keep::ALL);
        self.leave(check.it);
        if check.executes {
            let (exception, ret) = (field!(exception), field!(ret));
            asm!(self
                ; cmp DWORD [r14 + exception], 0 ; je =>nocp
                ; mov DWORD [r14 + ret], check.pc.cast_signed()
            );
            self.exit_raise(Raise::Exception(check.pc), check.before);
            asm!(self; =>nocp);
        }
        self.raise_at(Exception::NoCp, check.pc, check.cycles);
    }

    /// The save block at `site`: `PreserveFPState`'s stores [DDI0553 rB.z §E2.1.331 p.2058-2060] at FPCAR, then the
    /// instruction at `ret` again; or, where the state holds a fault of the save, `TakePreserveFPException` in Rust.
    /// Where the first memory a store takes holds every word below its write limit, they are written in place, and the
    /// block goes back through the indirect table, but with an ITSTATE, which the table's key doesn't hold. Every other
    /// way leaves by the exit that lets the engine end the run, drop changed code, and ask what the core does. The
    /// registers, UNKNOWN after the save, keep their values.
    pub(super) fn save_block(&mut self, site: &Site) {
        self.begin(site);
        let (derived, exception, ret) = (field!(derived), field!(exception), field!(ret));
        let (decide, slow, leave) = (self.label(), self.label(), self.label());
        asm!(self; cmp DWORD [r14 + derived], 0 ; jne =>decide);
        let at = |x: &mut Self, into: Rd| asm!(x; mov Rd(into.id()), DWORD [r14 + FPCAR]);
        let saved = |x: &mut Self| {
            asm!(x
                ; and DWORD [r14 + FPCCR], !LSPACT.cast_signed()
                ; mov DWORD [r14 + exception], 0
            );
        };
        if self.words_in_place(true, slow, at) {
            saved(self);
            asm!(self
                ; cmp DWORD [r14 + field!(itstate)], 0 ; jne =>leave
                ; mov eax, DWORD [r14 + ret]
            );
            self.out.exit_indirect(HostReg::Rax, site.cost);
        }
        asm!(self; =>slow);
        let stage = self.out.stage();
        self.words_by_access(true, at);
        self.out.unstage(stage);
        saved(self);
        asm!(self; jmp =>leave ; =>decide);
        // #[gamma::skip(literal.int_increment, reason = "the callee ignores this argument")]
        self.out.call_state::<Armv8m>(take_preserve_fp_exception, 0);
        asm!(self; =>leave ; mov eax, DWORD [r14 + ret]);
        self.out
            .exit_ended(EndAt::Reg(HostReg::Rax), site.cost, IT_IN_STATE);
    }

    /// The 17 words between the state and the memory from the address on that `at` writes into a register: stores if
    /// `write`, else loads, in place, where the first memory that takes them holds every one, by one test, else to
    /// `slow`; whether there is such a memory, else no code. Clobbers ecx and xmm0.
    // #[gamma::skip(fn_value.bool_false, reason = "each word by the engine's access gives the same, only slower")]
    fn words_in_place(
        &mut self,
        write: bool,
        slow: DynamicLabel,
        at: impl Fn(&mut Self, Rd),
    ) -> bool {
        let Some((memory, below)) = self.frame_memory(write, CONTEXT) else {
            return false;
        };
        let base = memory.base.wrapping_neg().cast_signed();
        let host = self.out.context_at(memory.host);
        at(self, Rd(Index::RCX));
        asm!(self
            ; add ecx, base
            ; cmp ecx, below.cast_signed() ; jae =>slow
            ; add rcx, QWORD [rsp + host]
        );
        // #[gamma::skip(collection.reverse_array, reason = "four stores or loads, in any order")]
        for at in [0_i32, 0x10, 0x20, 0x30] {
            if write {
                asm!(self; movups xmm0, [r14 + S0 + at] ; movups [rcx + at], xmm0);
            } else {
                asm!(self; movups xmm0, [rcx + at] ; movups [r14 + S0 + at], xmm0);
            }
        }
        if write {
            asm!(self; movd xmm0, [r14 + FPSCR] ; movd [rcx + 0x40], xmm0);
        } else {
            asm!(self; mov ecx, [rcx + 0x40]);
            self.load_fpscr(Rd(Index::RCX));
        }
        // #[gamma::skip(literal.bool_flip, reason = "the words move again by the engine's access, whose code lies behind this")]
        true
    }

    /// As [`Self::words_in_place`], each word by the engine's access, S0 to S15 by a loop, whose offset is in word 8 of
    /// the open stage. After a load that faults, the registers loaded before it keep their new values.
    fn words_by_access(&mut self, write: bool, at: impl Fn(&mut Self, Rd)) {
        let (rax, next) = (Rd(Index::RAX), self.label());
        asm!(self; mov DWORD [rsp + 0x20], 0 ; =>next);
        at(self, rax);
        asm!(self; mov ecx, DWORD [rsp + 0x20] ; add eax, ecx);
        // #[gamma::skip(cond.always_true, reason = "a load leaves edx, which the frame's stage holds, unread")]
        if write {
            asm!(self; mov edx, DWORD [r14 + rcx + S0]);
        }
        self.word_access(write);
        if !write {
            asm!(self; mov ecx, DWORD [rsp + 0x20] ; mov DWORD [r14 + rcx + S0], eax);
        }
        let singles = SINGLES.cast_signed();
        asm!(self
            ; add DWORD [rsp + 0x20], 4
            ; cmp DWORD [rsp + 0x20], singles ; jb =>next
        );
        at(self, rax);
        asm!(self; add eax, singles);
        // #[gamma::skip(cond.always_true, reason = "a load leaves edx, which the frame's stage holds, unread")]
        if write {
            self.read_fpscr(Rd(Index::RDX));
        }
        self.word_access(write);
        if !write {
            self.load_fpscr(rax);
        }
    }

    /// Writes `value`, a frame's word, into FPSCR: its bits, the others being RES0. Clobbers `value`.
    fn load_fpscr(&mut self, value: Rd) {
        asm!(self; and Rd(value.id()), FPSCR_BITS);
        self.write_fpscr(value);
    }

    /// The address of the FP words of the frame at SP into `into`.
    fn words_in_frame(&mut self, into: Rd) {
        let sp = Rd(MAP[SP_HOST].into());
        self.lea(into, sp, IN_FRAME.cast_signed());
    }

    /// Stores the FP words of the frame at SP [DDI0553 rB.z §E2.1.335 p.2062 lines 59-64].
    pub(super) fn store_fp_frame(&mut self) {
        let (slow, stored) = (self.label(), self.label());
        // #[gamma::skip(cond.always_false, reason = "each word by the engine's access gives the same, only slower")]
        if self.words_in_place(true, slow, Self::words_in_frame) {
            asm!(self; jmp =>stored);
        }
        asm!(self; =>slow);
        let stage = self.out.stage();
        self.words_by_access(true, Self::words_in_frame);
        self.out.unstage(stage);
        asm!(self; =>stored);
    }

    /// Loads the FP words of the frame at SP [DDI0553 rB.z §E2.1.330 p.2057-2058 lines 123-131], eax and edx kept; one
    /// among the core's own registers is UNSTKERR through the call at `decision`, before a load, as of the first 8.
    pub(super) fn load_fp_frame(&mut self, decision: DynamicLabel) {
        let (slow, loaded) = (self.label(), self.label());
        // #[gamma::skip(cond.always_false, reason = "each word by the engine's access gives the same, only slower")]
        if self.words_in_place(false, slow, Self::words_in_frame) {
            asm!(self; jmp =>loaded);
        }
        asm!(self; =>slow);
        self.refuse_own_registers((IN_FRAME, CONTEXT), decision);
        let stage = self.out.stage();
        asm!(self; mov DWORD [rsp + 0x18], eax ; mov DWORD [rsp + 0x1C], edx);
        self.words_by_access(false, Self::words_in_frame);
        asm!(self; mov eax, DWORD [rsp + 0x18] ; mov edx, DWORD [rsp + 0x1C]);
        self.out.unstage(stage);
        asm!(self; =>loaded);
    }

    /// To `refused` where CP10 doesn't let code of the mode `mode` run FP instructions (`CheckCPEnabled` [DDI0553 rB.z
    /// §E2.1.45 p.1941]); CP10 10, which is UNPREDICTABLE, refuses as 00. Clobbers ecx.
    pub(super) fn cp10(&mut self, mode: Mode, refused: DynamicLabel) {
        let (control, ipsr) = (field!(control), field!(ipsr));
        let lets = self.label();
        asm!(self
            ; mov ecx, DWORD [r14 + CPACR] ; shr ecx, 20 ; and ecx, 3
            ; cmp ecx, 3 ; je =>lets
            ; cmp ecx, 1 ; jne =>refused
        );
        if mode == Mode::Current {
            asm!(self; cmp DWORD [r14 + ipsr], 0 ; jne =>lets);
        }
        if mode != Mode::Handler {
            asm!(self; test DWORD [r14 + control], 1 ; jnz =>refused);
        }
        asm!(self; =>lets);
    }

    /// To `fp` where an FP context is active, CONTROL.FPCA 1.
    pub(crate) fn if_fp_context(&mut self, fp: DynamicLabel) {
        let control = field!(control);
        asm!(self; test DWORD [r14 + control], FPCA.cast_signed() ; jnz =>fp);
    }

    /// To `reserved` where an entry only reserves its frame's FP words, FPCCR.LSPEN 1.
    pub(super) fn if_reserved(&mut self, reserved: DynamicLabel) {
        asm!(self; test DWORD [r14 + FPCCR], LSPEN.cast_signed() ; jnz =>reserved);
    }

    /// To `load` unless the registers still hold the FP context of the frame a return pops, FPCCR.LSPACT 1, which ends
    /// here.
    pub(super) fn unless_held(&mut self, load: DynamicLabel) {
        asm!(self
            ; test DWORD [r14 + FPCCR], LSPACT.cast_signed() ; jz =>load
            ; and DWORD [r14 + FPCCR], !LSPACT.cast_signed()
        );
    }

    /// A return's clearing of the returning handler's FP context, S0 to S15 and FPSCR 0, where FPCCR.CLRONRET and
    /// CONTROL.FPCA are 1 [DDI0553 rB.z §E2.1.121 p.1972 lines 27-42]. Two choices of the simulator, the pseudocode's:
    /// no check of CP10, which Armv8.0-M's has not (line 36), where rule RQFCN asks for one [§B3.22 p.120]; and with
    /// LSPACT 1 too, so that a return that then loads nothing leaves zeros.
    pub(crate) fn write_clear_on_return(&mut self) {
        let control = field!(control);
        let kept = self.label();
        asm!(self
            ; test DWORD [r14 + FPCCR], CLRONRET.cast_signed() ; jz =>kept
            ; test DWORD [r14 + control], FPCA.cast_signed() ; jz =>kept
            ; xorps xmm0, xmm0
        );
        // #[gamma::skip(collection.reverse_array, reason = "four stores, in any order")]
        for at in [0_i32, 0x10, 0x20, 0x30] {
            asm!(self; movups [r14 + S0 + at], xmm0);
        }
        asm!(self; mov DWORD [r14 + FPSCR], 0 ; =>kept);
    }

    /// Makes the next FP instruction run the check, by the code and by the word.
    pub(crate) fn clear_ready(&mut self) {
        asm!(self; mov DWORD [r14 + READY], 0);
        self.fp_ready = false;
    }

    /// The value of S`n` into `into`.
    pub(crate) fn read_s(&mut self, n: u32, into: Rd) {
        asm!(self; mov Rd(into.id()), DWORD [r14 + s_field(n)]);
    }

    /// Writes `value` into S`n`.
    pub(crate) fn write_s(&mut self, n: u32, value: Rd) {
        asm!(self; mov DWORD [r14 + s_field(n)], Rd(value.id()));
    }

    /// Writes the constant `value` into S`n`.
    pub(crate) fn write_s_imm(&mut self, n: u32, value: u32) {
        asm!(self; mov DWORD [r14 + s_field(n)], value.cast_signed());
    }

    /// FPSCR into `into`.
    pub(crate) fn read_fpscr(&mut self, into: Rd) {
        asm!(self; mov Rd(into.id()), DWORD [r14 + FPSCR]);
    }

    /// Writes `value` into FPSCR.
    pub(crate) fn write_fpscr(&mut self, value: Rd) {
        asm!(self; mov DWORD [r14 + FPSCR], Rd(value.id()));
    }
}
