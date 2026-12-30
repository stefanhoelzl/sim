//! The FP registers and the FP check in the generated code (specs/planned/floating-point/fp-state.md, "How"): only this
//! module knows their offsets (`field!` refuses `fp`). The check tests the state's word `ready` and calls
//! [`execute_fp_check`] where it is 0, on a cold path, which raises NOCP where the word is 0 after it too. The emitter
//! tracks that the check holds, so the FP instructions behind it have no test, until a writer of what the word mirrors,
//! a boundary of a stepping version, or a path that joins without it. An instruction that rounds, compares, or converts
//! calls the soft float with the words of its registers and FPSCR ([`Emitter::soft_float`],
//! specs/planned/floating-point/soft-float.md, "How").
//!
//! ```text
//!        cmp [ready], 0 ; je cold       the first FP instruction of a block
//!  back: ...
//!  cold: execute_fp_check ; cmp [ready], 0 ; jne back ; NOCP
//! ```

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::{Arg, BlockOut, ColdLabel};

use super::emitter::{Emitter, Rd, asm};
use super::flags::{Keep, Tracker};
use super::memory::{Cold, Path};
use crate::fpu::{FpState, execute_fp_check};
use crate::softfloat::Operation;
use crate::{Armv8m, Exception};

/// The displacements of S0, FPSCR, and the check's word from the state register.
const S0: i32 = BlockOut::field(FpState::S_AT);
const FPSCR: i32 = BlockOut::field(FpState::FPSCR_AT);
pub(super) const READY: i32 = BlockOut::field(FpState::READY_AT);

/// The displacement of S`n`, `n` below 32.
const fn s_field(n: u32) -> i32 {
    S0 + 4 * n.cast_signed()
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
    /// The instruction's ITSTATE, and what the code before it knows of the state word's.
    it: u8,
    it_word: Option<u8>,
    /// Where the flags are at the check.
    flags: Tracker,
}

impl Emitter<'_> {
    /// The FP check of the instruction, before anything else it does: no code where the code before it made the check.
    pub(super) fn fp_check(&mut self) {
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
            it: self.itstate.bits(),
            it_word: self.it_word,
            flags: self.flags,
        })));
        self.fp_ready = true;
    }

    /// The cold path of `check`: the call, which reads and writes no register of the map, then back, or NOCP at the
    /// instruction, the state as before it, its flags and ITSTATE in their words.
    pub(super) fn write_fp_check(&mut self, check: Check) {
        let back = check.back;
        self.out.bind_cold(check.label);
        self.out.call_state::<Armv8m>(execute_fp_check, 0);
        asm!(self ; cmp DWORD [r14 + READY], 0 ; jne =>back);
        (self.flags, self.it_word, self.keep) = (check.flags, check.it_word, Keep::ALL);
        self.leave(check.it);
        self.raise_at(Exception::NoCp, check.pc, check.cycles);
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

    /// Calls the soft float's `operation` with `args` and FPSCR; its result into S`d`, where there is one, and the new
    /// FPSCR. No scratch register is held: the call clobbers them all.
    pub(crate) fn soft_float(&mut self, operation: Operation, args: [Arg; 3], d: Option<u32>) {
        self.clobber();
        let [a, b, c] = args;
        self.out.call_value(operation, [a, b, c, Arg::Field(FPSCR)]);
        if let Some(d) = d {
            asm!(self; mov DWORD [r14 + s_field(d)], eax);
        }
        asm!(self; shr rax, 32 ; mov DWORD [r14 + FPSCR], eax);
    }

    /// Writes `value` into FPSCR.
    pub(crate) fn write_fpscr(&mut self, value: Rd) {
        asm!(self; mov DWORD [r14 + FPSCR], Rd(value.id()));
    }
}
