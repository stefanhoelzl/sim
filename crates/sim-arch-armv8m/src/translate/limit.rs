//! The stack limit's check (specs/planned/exceptions/derived-exceptions.md, "The limit, chosen at run time"): a value
//! about to become SP against the larger of MSPLIM and PSPLIM first, the state's `StackLimits`, at or above which no
//! limit is violated; only below it the limit of the active stack, `LookUpSPLim` by the mode and CONTROL.SPSEL
//! [DDI0553 rB.z §E2.1.278 p.2036], which the block key doesn't hold, read from the state, and `ViolatesSPLim` with
//! CCR.STKOFHFNMIGN 0 [§E2.1.432 p.2093]. An instruction's check comes before its accesses and raises STKOF; the
//! entry's is the exception block's. MSR's write of a limit, [`write_limit`], is the generated code's one writer of
//! the limits and of the larger: only this module knows their offsets (`field!` refuses `limits`).
//!
//! ```text
//!  cmp value, larger ; jae ok                                      at or above both: no look-up
//!  the active stack's limit ; cmp value, limit ; jae ok            below it: STKOF
//! ```

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::BlockOut;
use sim::desc::x86;

use super::FlagScope;
use super::emitter::{Emitter, Rd, asm};
use crate::state::Exception;
use crate::state::StackLimits;

/// The displacements of MSPLIM, PSPLIM, and the larger of them from the state register.
const MSPLIM: i32 = BlockOut::field(StackLimits::MSPLIM_AT);
const PSPLIM: i32 = BlockOut::field(StackLimits::PSPLIM_AT);
const LARGER: i32 = BlockOut::field(StackLimits::LARGER_AT);

/// The displacement of PSPLIM if `process`, else of MSPLIM.
const fn limit(process: bool) -> i32 {
    if process { PSPLIM } else { MSPLIM }
}

/// MSR's write of `v` to PSPLIM if `process`, else to MSPLIM, bits 2:0 cleared [DDI0553 rB.z §C2.4.126 p.762], and of
/// the larger of the two limits, with `t`: the generated code's one writer of the limits.
pub(crate) fn write_limit(f: &mut FlagScope<'_, '_>, process: bool, (v, t): (Rd, Rd)) {
    let (at, other) = (limit(process), limit(!process));
    let (v, t) = (v.id(), t.id());
    x86!(f
        ; and Rd(v), -8
        ; mov DWORD [r14 + at], Rd(v)
        ; mov Rd(t), DWORD [r14 + other]
        ; cmp Rd(t), Rd(v)
        ; cmovb Rd(t), Rd(v)
        ; mov DWORD [r14 + LARGER], Rd(t)
    );
}

/// MRS's read of PSPLIM if `process`, else of MSPLIM, into `s`.
pub(crate) fn read_limit(f: &mut FlagScope<'_, '_>, process: bool, s: Rd) {
    let (at, s) = (limit(process), s.id());
    x86!(f; mov Rd(s), DWORD [r14 + at]);
}

impl Emitter<'_> {
    /// Jumps to `ok` where `value` isn't below the active stack's limit, else falls through with the limit in `limit`:
    /// a compare against the larger limit first, so that a value at or above both looks neither IPSR nor CONTROL up.
    pub(super) fn below_limit(&mut self, value: Rd, limit: Rd, ok: DynamicLabel) {
        let (control, ipsr) = (field!(control), field!(ipsr));
        let (v, l) = (value.id(), limit.id());
        asm!(self
            ; cmp Rd(v), DWORD [r14 + LARGER] ; jae =>ok
            ; mov Rd(l), DWORD [r14 + MSPLIM]
            ; test DWORD [r14 + control], 2 ; jz >main
            ; cmp DWORD [r14 + ipsr], 0 ; jne >main
            ; mov Rd(l), DWORD [r14 + PSPLIM]
            ; main:
            ; cmp Rd(v), Rd(l) ; jae =>ok
        );
    }

    /// The check of the instruction's write of `value` to SP, before any access of it (`RSPCheck`, `_SP` [DDI0553 rB.z
    /// §E2.1.356 p.2067, §E2.1.12 p.1931 lines 23-41]): below the active stack's limit, STKOF, raised at the instruction
    /// with the state as before it, its flags and ITSTATE in their words, SP as it was. The caller keeps `value`.
    pub(crate) fn sp_limit(&mut self, value: Rd) {
        let itstate = self.itstate.bits();
        self.leave(itstate);
        self.flags.forget_host();
        let ok = self.out.asm().new_dynamic_label();
        let limit = self.scratch();
        self.below_limit(value, limit, ok);
        self.free(limit);
        let cycles = self.site.cycles.saturating_add(self.site.exception);
        self.raise_at(Exception::StackOverflow, self.site.pc, cycles);
        asm!(self; =>ok);
    }
}
