//! The parts of the entry and of the return that an interrupt has of its own, the exception numbers from 16 on: its
//! bits in the words of the state's `Interrupts`, with the counts in the state's words `active` and `pending`
//! (specs/architecture/interrupts.md, "The interrupts and their counts"). They are the generated code's one writer of
//! the bits: only this module knows their offsets (`field!` refuses `interrupts`). Both lie out of the line of a system
//! exception's entry and return, which test the number once. A bit test by a register's number takes the bit's whole
//! offset, past its word, from the memory operand.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::BlockOut;

use super::emitter::{Emitter, asm};
use crate::interrupts::{FIRST, Interrupts, ONE};

/// The displacements of the pending, the active, and the lines' bits from the state register.
const PENDING: i32 = BlockOut::field(Interrupts::PENDING_AT);
const ACTIVE: i32 = BlockOut::field(Interrupts::ACTIVE_AT);
const HIGH: i32 = BlockOut::field(Interrupts::HIGH_AT);

/// Interrupt 0's exception number, and one interrupt in a count, as immediates.
pub(super) const IRQ0: i32 = FIRST.cast_signed();
const COUNTED: i32 = ONE.cast_signed();

impl Emitter<'_> {
    /// `ActivateException`'s bits [DDI0553 rB.z §E2.1.16 p.1932-1933] of the interrupt whose exception number is in
    /// ecx, at `interrupt`, then to `back`: active and no longer pending, with both counts. The exception taken is
    /// pending and enabled, since the decision chooses among those and no instruction runs between it and the entry, so
    /// its count falls by one. Clobbers edx.
    pub(super) fn activate_interrupt(&mut self, interrupt: DynamicLabel, back: DynamicLabel) {
        let (active, pending) = (field!(active), field!(pending));
        asm!(self
            ; =>interrupt
            ; lea edx, [rcx - IRQ0]
            ; btr DWORD [r14 + PENDING], edx
            ; bts DWORD [r14 + ACTIVE], edx
            ; sub DWORD [r14 + pending], COUNTED
            ; add DWORD [r14 + active], COUNTED
            ; jmp =>back
        );
    }

    /// The number of the interrupt whose exception number is in eax into edx, and to `inactive` where it isn't active.
    pub(super) fn interrupt_active(&mut self, inactive: DynamicLabel) {
        asm!(self
            ; lea edx, [rax - IRQ0]
            ; bt DWORD [r14 + ACTIVE], edx ; jnc =>inactive
        );
    }

    /// Clears the active bit of the interrupt whose number is in edx, which is active, and counts it out of the state's
    /// word `active` in ecx.
    pub(super) fn clear_interrupt(&mut self) {
        asm!(self
            ; btr DWORD [r14 + ACTIVE], edx
            ; sub ecx, COUNTED
        );
    }

    /// The return's sample of the line of the interrupt whose number is in edx [PM0264 r8 §4.2.10.1 p.182]: to `high`
    /// where it is high.
    pub(super) fn sample_line(&mut self, high: DynamicLabel) {
        asm!(self; bt DWORD [r14 + HIGH], edx ; jc =>high);
    }
}
